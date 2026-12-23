use super::{
    error::OrderError,
    ledger::{
        append_order_event, insert_order_header, insert_order_lines, insert_order_payments,
        update_session_expected_cash, NewOrderHeader,
    },
    models::{CreateOrderRequest, OrderEditRequest, OrderSnapshot, ParkCartRequest},
    repository::{
        find_by_client_order_id, load_order_snapshot, next_order_no, require_open_session,
    },
};
use crate::{
    entities::{order_items, parked_carts, store_settings},
    shared::{allocate_by_weight, Cents},
};
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter,
    Set, TransactionTrait,
};
use serde_json::json;
use uuid::Uuid;

pub async fn upsert_parked_cart(
    db: &DatabaseConnection,
    req: ParkCartRequest,
) -> Result<parked_carts::Model, OrderError> {
    let now = req.updated_at.to_rfc3339();
    if let Some(id) = req.id {
        let res = parked_carts::Entity::update_many()
            .col_expr(parked_carts::Column::Label, Expr::value(req.label))
            .col_expr(parked_carts::Column::ItemsJson, Expr::value(req.items_json))
            .col_expr(parked_carts::Column::Version, Expr::col(parked_carts::Column::Version).add(1))
            .col_expr(parked_carts::Column::UpdatedAt, Expr::value(now))
            .filter(parked_carts::Column::Id.eq(&id))
            .filter(parked_carts::Column::Version.eq(req.expected_version))
            .exec(db)
            .await?;
        if res.rows_affected == 0 {
            return Err(OrderError::ParkedCartVersionConflict(id));
        }
        return parked_carts::Entity::find_by_id(id.clone())
            .one(db)
            .await?
            .ok_or(OrderError::ParkedCartNotFound(id));
    }

    Ok(parked_carts::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        session_id: Set(req.session_id),
        label: Set(req.label),
        items_json: Set(req.items_json),
        version: Set(1),
        updated_at: Set(now),
    }
    .insert(db)
    .await?)
}

pub async fn create_order(
    db: &DatabaseConnection,
    req: CreateOrderRequest,
) -> Result<OrderSnapshot, OrderError> {
    let txn = db.begin().await?;
    if let Some(existing) = find_by_client_order_id(&txn, &req.client_order_id).await? {
        txn.commit().await?;
        return load_order_snapshot(db, &existing.id).await;
    }
    if req.lines.is_empty() {
        return Err(OrderError::Validation("Order must contain at least one line item".into()));
    }

    let session = require_open_session(&txn, &req.session_id).await?;
    let gross: i64 = req.lines.iter().map(|l| l.unit_price.as_i64() * l.quantity).sum();
    let discount = req.discount.as_i64();
    let net = gross - discount;
    let tender_sum: i64 = req.payments.iter().map(|p| p.amount.as_i64()).sum();
    if tender_sum != net {
        return Err(OrderError::PaymentMismatch { net_cents: net, paid_cents: tender_sum });
    }

    let weights: Vec<i64> = req.lines.iter().map(|l| l.unit_price.as_i64() * l.quantity).collect();
    let line_discounts = allocate_by_weight(Cents::new(discount), &weights);
    let tax: i64 = req
        .lines
        .iter()
        .zip(line_discounts.iter())
        .map(|(l, d)| {
            let line_net = l.unit_price.as_i64() * l.quantity - d.as_i64();
            l.tax_rate.extract_inclusive_tax(Cents::new(line_net)).as_i64()
        })
        .sum();
    let tip: i64 = req.payments.iter().map(|p| p.tip.as_i64()).sum();

    let order_id = Uuid::now_v7().to_string();
    let order_no = next_order_no(&txn, &session.business_date).await?;
    let paid_iso = req.paid_at.to_rfc3339();
    let rounding = store_settings::Entity::find()
        .one(&txn)
        .await?
        .map_or(0, |s| s.cash_rounding_cents);

    insert_order_header(
        &txn,
        NewOrderHeader {
            id: order_id.clone(),
            order_no,
            client_order_id: &req.client_order_id,
            session_id: &req.session_id,
            business_date: &session.business_date,
            customer_id: req.customer_id,
            service_type: &req.service_type,
            table_number: req.table_number,
            gross,
            discount,
            adjustment: 0,
            net,
            tax,
            tip,
            paid_at_iso: &paid_iso,
        },
    )
    .await?;
    insert_order_lines(&txn, &order_id, &req.lines, &line_discounts, &paid_iso).await?;
    insert_order_payments(&txn, &order_id, &req.payments, rounding, &paid_iso).await?;

    let cash_paid: i64 = req
        .payments
        .iter()
        .filter(|p| p.method == "CASH")
        .map(|p| p.amount.as_i64())
        .sum();
    update_session_expected_cash(&txn, session, cash_paid).await?;

    let event_key = format!("ORDER_PAID:{}", req.client_order_id);
    append_order_event(
        &txn,
        &req.session_id,
        &order_id,
        &event_key,
        &req.actor_id,
        "ORDER_PAID",
        net,
        &json!({ "order_no": order_no }).to_string(),
        &paid_iso,
    )
    .await?;

    txn.commit().await?;
    load_order_snapshot(db, &order_id).await
}

pub async fn edit_order_before_completion(
    db: &DatabaseConnection,
    req: OrderEditRequest,
) -> Result<OrderSnapshot, OrderError> {
    let txn = db.begin().await?;
    let snap = load_order_snapshot(&txn, &req.order_id).await?;
    if snap.order.fulfillment_status == "COMPLETED" {
        return Err(OrderError::OrderEditAfterPreparation(req.order_id));
    }

    let item = snap
        .items
        .into_iter()
        .find(|i| i.id == req.item_id)
        .ok_or_else(|| OrderError::OrderItemNotFound(req.item_id.clone()))?;
    if item.prepared_quantity > 0 || req.new_quantity < item.quantity {
        return Err(OrderError::NegativeOrderEditDelta);
    }

    let extra_qty = req.new_quantity - item.quantity;
    if extra_qty == 0 {
        txn.commit().await?;
        return load_order_snapshot(db, &req.order_id).await;
    }

    let delta_cents = item.unit_price_snapshot_cents * extra_qty;
    if req.additional_payment.amount.as_i64() != delta_cents {
        return Err(OrderError::PaymentMismatch {
            net_cents: delta_cents,
            paid_cents: req.additional_payment.amount.as_i64(),
        });
    }

    let next_net = item.net_line_amount_cents + delta_cents;
    let next_tax = Cents::new(next_net);
    let bps = crate::shared::TaxBps::new(item.tax_rate_bps).extract_inclusive_tax(next_tax).as_i64();
    let mut active_item: order_items::ActiveModel = item.into();
    active_item.quantity = Set(req.new_quantity);
    active_item.net_line_amount_cents = Set(next_net);
    active_item.tax_amount_cents = Set(bps);
    active_item.update(&txn).await?;

    let order_id = snap.order.id.clone();
    let session_id = snap.order.session_id.clone();
    let next_gross = snap.order.gross_amount_cents + delta_cents;
    let next_order_net = snap.order.net_amount_cents + delta_cents;
    let next_order_tax = snap.order.tax_amount_cents + (bps - active_item.tax_amount_cents.unwrap());
    let mut active_ord: crate::entities::orders::ActiveModel = snap.order.into();
    active_ord.gross_amount_cents = Set(next_gross);
    active_ord.net_amount_cents = Set(next_order_net);
    active_ord.tax_amount_cents = Set(next_order_tax);
    active_ord.update(&txn).await?;

    let edited_iso = req.edited_at.to_rfc3339();
    insert_order_payments(&txn, &order_id, &[req.additional_payment], 0, &edited_iso).await?;
    append_order_event(
        &txn,
        &session_id,
        &order_id,
        &req.idempotency_key,
        &req.actor_id,
        "ORDER_EDITED",
        delta_cents,
        &json!({ "item_id": req.item_id, "new_quantity": req.new_quantity }).to_string(),
        &edited_iso,
    )
    .await?;

    txn.commit().await?;
    load_order_snapshot(db, &order_id).await
}
