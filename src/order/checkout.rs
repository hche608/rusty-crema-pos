use super::error::OrderError;
use super::ledger::{
    enqueue_sync_event, insert_order_header, insert_order_lines, insert_payment_and_event,
    next_order_number, NewOrderHeader,
};
use super::models::{
    CheckoutLine, CreateOrderRequest, OrderEditRequest, OrderSnapshot, UpsertParkedCartRequest,
};
use super::repository::{find_by_client_order_id, load_order_snapshot};
use crate::catalog::{deduct_cabinet_stock, deduct_recipe_ingredients};
use crate::entities::{order_events, order_items, orders, parked_carts, pos_sessions};
use crate::loyalty::{redeem_gift_card_in_tx, RedeemGiftCardRequest};
use crate::shared::{allocate_discounts, allocate_taxes, next_chain_hash, Cents};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseBackend, DatabaseConnection, EntityTrait, QueryFilter,
    QueryOrder, Set, Statement, TransactionTrait,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

#[derive(Deserialize)]
struct ModifierSnapshotEntry {
    #[serde(default)]
    price_delta: i64,
    #[serde(default)]
    quantity: Option<i64>,
}

pub fn compute_line_effective_unit_price(
    base_unit_price: i64,
    modifiers_snapshot_json: &str,
) -> i64 {
    let entries: Vec<ModifierSnapshotEntry> =
        serde_json::from_str(modifiers_snapshot_json).unwrap_or_default();
    let mods_delta: i64 = entries
        .into_iter()
        .map(|m| m.price_delta.saturating_mul(m.quantity.unwrap_or(1)))
        .sum();
    base_unit_price.saturating_add(mods_delta)
}

pub async fn upsert_parked_cart(
    db: &DatabaseConnection,
    req: UpsertParkedCartRequest,
) -> Result<(String, i64), OrderError> {
    let now = req.updated_at.to_rfc3339();
    if let Some(id) = req.cart_id {
        let existing = parked_carts::Entity::find_by_id(&id)
            .one(db)
            .await?
            .ok_or_else(|| OrderError::ParkedCartNotFound(id.clone()))?;
        if existing.status != "ACTIVE" {
            return Err(OrderError::ParkedCartNotFound(id));
        }
        let expected = req.expected_version.unwrap_or(existing.version);
        if existing.version != expected {
            return Err(OrderError::ParkedCartVersionConflict(id));
        }
        let next_ver = existing.version + 1;
        let sql = "UPDATE parked_carts SET cart_tag = $1, items_json = $2, subtotal = $3, \
                   version = $4, updated_at = $5 WHERE id = $6 AND version = $7 AND status = 'ACTIVE'";
        let exec = db
            .execute(Statement::from_sql_and_values(
                db.get_database_backend(),
                sql,
                [
                    req.cart_tag.into(),
                    req.items_json.into(),
                    req.subtotal.0.into(),
                    next_ver.into(),
                    now.into(),
                    id.clone().into(),
                    expected.into(),
                ],
            ))
            .await?;
        if exec.rows_affected() == 0 {
            return Err(OrderError::ParkedCartVersionConflict(id));
        }
        return Ok((id, next_ver));
    }

    let id = Uuid::new_v4().to_string();
    parked_carts::ActiveModel {
        id: Set(id.clone()),
        session_id: Set(req.session_id),
        cart_tag: Set(req.cart_tag),
        items_json: Set(req.items_json),
        subtotal: Set(req.subtotal.0),
        version: Set(1),
        status: Set("ACTIVE".to_string()),
        created_at: Set(now.clone()),
        updated_at: Set(now),
    }
    .insert(db)
    .await?;
    Ok((id, 1))
}

pub async fn create_order(
    db: &DatabaseConnection,
    req: CreateOrderRequest,
) -> Result<OrderSnapshot, OrderError> {
    if req.lines.is_empty() {
        return Err(OrderError::EmptyOrder);
    }
    let txn = db.begin().await?;
    if let Some(existing_id) = find_by_client_order_id(&txn, &req.client_order_id).await? {
        txn.commit().await?;
        return load_order_snapshot(db, &existing_id).await;
    }

    let sess = pos_sessions::Entity::find_by_id(&req.session_id)
        .one(&txn)
        .await?
        .ok_or_else(|| OrderError::InvalidCheckout("Session not found".into()))?;
    if sess.status != "OPEN" {
        return Err(OrderError::SessionNotOpen(req.session_id));
    }

    let effective_lines: Vec<CheckoutLine> = req
        .lines
        .iter()
        .map(|l| {
            let eff_unit = compute_line_effective_unit_price(
                l.unit_price.0,
                &l.modifiers_snapshot_json,
            );
            let mut copy = l.clone();
            copy.unit_price = Cents(eff_unit);
            copy
        })
        .collect();

    let line_gross: Vec<Cents> = effective_lines
        .iter()
        .map(|l| Cents(l.unit_price.0.saturating_mul(l.quantity)))
        .collect();
    let gross_sum: i64 = line_gross.iter().map(|c| c.0).sum();
    if req.discount_total.0 < 0 || req.discount_total.0 > gross_sum {
        return Err(OrderError::InvalidCheckout("Discount exceeds gross total".into()));
    }

    let line_discounts = allocate_discounts(&line_gross, req.discount_total)?;
    let net_taxable_lines: Vec<(Cents, crate::shared::TaxBps)> = effective_lines
        .iter()
        .enumerate()
        .map(|(i, l)| (Cents(line_gross[i].0 - line_discounts[i].0), l.tax_rate_bps))
        .collect();
    let line_taxes = allocate_taxes(&net_taxable_lines)?;
    let tax_sum: i64 = line_taxes.iter().map(|c| c.0).sum();
    let net_sum = gross_sum - req.discount_total.0 + tax_sum;

    if let Some(ref card_id) = req.gift_card_id {
        redeem_gift_card_in_tx(
            &txn,
            RedeemGiftCardRequest {
                card_id: card_id.clone(),
                order_id: req.client_order_id.clone(),
                amount: Cents(net_sum),
                actor_id: req.actor_id.clone(),
                redeemed_at: req.paid_at.to_rfc3339(),
            },
        )
        .await
        .map_err(|e| OrderError::InvalidCheckout(e.to_string()))?;
    }

    for line in &effective_lines {
        if line.prep_station == "CABINET" {
            deduct_cabinet_stock(&txn, &sess.business_date, &line.product_id, line.quantity).await?;
        }
        deduct_recipe_ingredients(&txn, &line.product_id, line.quantity).await?;
    }

    let order_no = next_order_number(&txn, &sess.business_date).await?;
    let order_id = Uuid::new_v4().to_string();
    let paid_at_str = req.paid_at.to_rfc3339();

    insert_order_header(
        &txn,
        NewOrderHeader {
            id: order_id.clone(),
            order_no,
            client_order_id: &req.client_order_id,
            session_id: &req.session_id,
            business_date: &sess.business_date,
            service_type: &req.service_type,
            table_number: req.table_number.clone(),
            gross: gross_sum,
            discount: req.discount_total.0,
            tax: tax_sum,
            net: net_sum,
            paid_at: &paid_at_str,
            customer_id: req.customer_id.clone(),
        },
    )
    .await?;
    insert_order_lines(&txn, &order_id, &effective_lines, &line_discounts, &line_taxes).await?;
    insert_payment_and_event(
        &txn,
        &order_id,
        &req.payment_method,
        net_sum,
        &req.actor_id,
        &paid_at_str,
    )
    .await?;
    enqueue_sync_event(
        &txn,
        "ORDER",
        &order_id,
        json!({ "order_id": order_id, "order_no": order_no, "net_total": net_sum }),
        &paid_at_str,
    )
    .await?;

    if let Some(cart_id) = req.parked_cart_id {
        let sql = "UPDATE parked_carts SET status = 'CONVERTED', updated_at = $1 WHERE id = $2";
        txn.execute(Statement::from_sql_and_values(
            DatabaseBackend::Sqlite,
            sql,
            [paid_at_str.into(), cart_id.into()],
        ))
        .await?;
    }

    txn.commit().await?;
    load_order_snapshot(db, &order_id).await
}

pub async fn edit_order_item(
    db: &DatabaseConnection,
    order_id: &str,
    req: OrderEditRequest,
) -> Result<OrderSnapshot, OrderError> {
    let txn = db.begin().await?;
    let ord = orders::Entity::find_by_id(order_id)
        .one(&txn)
        .await?
        .ok_or_else(|| OrderError::OrderNotFound(order_id.to_string()))?;
    if ord.status != "PAID" {
        return Err(OrderError::OrderNotEditable(order_id.to_string(), ord.status));
    }

    let item = order_items::Entity::find_by_id(&req.order_item_id)
        .one(&txn)
        .await?
        .ok_or_else(|| OrderError::ItemNotFound(req.order_item_id.clone()))?;
    let new_unit = compute_line_effective_unit_price(
        item.unit_price_snapshot,
        &req.new_modifiers_snapshot_json,
    );
    let old_gross = item.unit_price_snapshot * item.quantity;
    let new_gross = new_unit * item.quantity;
    let delta_gross = new_gross - old_gross;
    if delta_gross < 0 {
        return Err(OrderError::InvalidCheckout(
            "Downgrade edits must use refund flow".into(),
        ));
    }
    let delta_tax = (delta_gross * item.tax_rate_snapshot_bps + 5_000) / 10_000;
    let delta_net = delta_gross + delta_tax;

    let mut active_item: order_items::ActiveModel = item.into();
    active_item.unit_price_snapshot = Set(new_unit);
    active_item.modifiers_snapshot_json = Set(req.new_modifiers_snapshot_json);
    active_item.tax_amount = Set(active_item.tax_amount.unwrap() + delta_tax);
    active_item.net_line_total = Set(active_item.net_line_total.unwrap() + delta_gross);
    active_item.update(&txn).await?;

    let mut active_ord: orders::ActiveModel = ord.into();
    active_ord.gross_total = Set(active_ord.gross_total.unwrap() + delta_gross);
    active_ord.tax_total = Set(active_ord.tax_total.unwrap() + delta_tax);
    active_ord.net_total = Set(active_ord.net_total.unwrap() + delta_net);
    active_ord.update(&txn).await?;

    let last = order_events::Entity::find()
        .filter(order_events::Column::OrderId.eq(order_id))
        .order_by_desc(order_events::Column::CreatedAt)
        .order_by_desc(order_events::Column::Id)
        .one(&txn)
        .await?;
    let payload = json!({ "item_id": req.order_item_id, "delta_net": delta_net }).to_string();
    let event_hash = next_chain_hash(last.as_ref().map(|r| r.event_hash.as_str()), &payload);
    order_events::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        order_id: Set(order_id.to_string()),
        event_type: Set("ORDER_EDITED".to_string()),
        actor_id: Set(req.actor_id),
        payload_json: Set(payload),
        prev_hash: Set(last.map(|r| r.event_hash)),
        event_hash: Set(event_hash),
        created_at: Set(req.edited_at.to_rfc3339()),
    }
    .insert(&txn)
    .await?;

    txn.commit().await?;
    load_order_snapshot(db, order_id).await
}
