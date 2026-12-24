use super::error::OrderError;
use super::ledger::{
    enqueue_sync_event, insert_order_header, insert_order_lines, insert_payment_and_event,
    next_order_number, NewOrderHeader,
};
use super::models::{CheckoutLine, CreateOrderRequest, OrderEditRequest, OrderSnapshot};
use super::repository::{find_by_client_order_id, load_order_snapshot};
use crate::catalog::{deduct_cabinet_stock, deduct_recipe_ingredients};
use crate::entities::{order_events, order_items, orders, pos_sessions};
use crate::loyalty::{redeem_gift_card_in_tx, RedeemGiftCardRequest};
use crate::shared::{allocate_discounts, allocate_taxes, next_chain_hash, Cents};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseBackend, DatabaseConnection,
    EntityTrait, QueryFilter, QueryOrder, Set, Statement, TransactionTrait,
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

    let sess = require_open_session(&txn, &req.session_id).await?;
    let effective_lines = resolve_effective_lines(&req.lines);
    let line_gross: Vec<Cents> = effective_lines
        .iter()
        .map(|l| Cents(l.unit_price.0.saturating_mul(l.quantity)))
        .collect();
    let gross_sum: i64 = line_gross.iter().map(|c| c.0).sum();
    if req.discount_total.0 < 0 || req.discount_total.0 > gross_sum {
        return Err(OrderError::InvalidCheckout("Discount exceeds gross total".into()));
    }

    let line_discounts = allocate_discounts(&line_gross, req.discount_total)?;
    let taxable: Vec<(Cents, crate::shared::TaxBps)> = effective_lines
        .iter()
        .enumerate()
        .map(|(i, l)| (Cents(line_gross[i].0 - line_discounts[i].0), l.tax_rate_bps))
        .collect();
    let line_taxes = allocate_taxes(&taxable)?;
    let tax_sum: i64 = line_taxes.iter().map(|c| c.0).sum();
    let net_sum = gross_sum - req.discount_total.0 + tax_sum;

    apply_tender_and_stock(&txn, &req, &sess.business_date, &effective_lines, net_sum).await?;
    let order_id = persist_order_records(
        &txn,
        &req,
        &sess.business_date,
        &effective_lines,
        &line_discounts,
        &line_taxes,
        gross_sum,
        tax_sum,
        net_sum,
    )
    .await?;

    txn.commit().await?;
    load_order_snapshot(db, &order_id).await
}

async fn require_open_session<C: ConnectionTrait>(
    conn: &C,
    session_id: &str,
) -> Result<pos_sessions::Model, OrderError> {
    let sess = pos_sessions::Entity::find_by_id(session_id)
        .one(conn)
        .await?
        .ok_or_else(|| OrderError::InvalidCheckout("Session not found".into()))?;
    if sess.status != "OPEN" {
        return Err(OrderError::SessionNotOpen(session_id.to_string()));
    }
    Ok(sess)
}

fn resolve_effective_lines(lines: &[CheckoutLine]) -> Vec<CheckoutLine> {
    lines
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
        .collect()
}

async fn apply_tender_and_stock<C: ConnectionTrait>(
    conn: &C,
    req: &CreateOrderRequest,
    business_date: &str,
    lines: &[CheckoutLine],
    net_sum: i64,
) -> Result<(), OrderError> {
    if let Some(ref card_id) = req.gift_card_id {
        redeem_gift_card_in_tx(
            conn,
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
    for line in lines {
        if line.prep_station == "CABINET" {
            deduct_cabinet_stock(conn, business_date, &line.product_id, line.quantity).await?;
        }
        deduct_recipe_ingredients(conn, &line.product_id, line.quantity).await?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn persist_order_records<C: ConnectionTrait>(
    conn: &C,
    req: &CreateOrderRequest,
    business_date: &str,
    lines: &[CheckoutLine],
    line_discounts: &[Cents],
    line_taxes: &[Cents],
    gross_sum: i64,
    tax_sum: i64,
    net_sum: i64,
) -> Result<String, OrderError> {
    let order_no = next_order_number(conn, business_date).await?;
    let order_id = Uuid::new_v4().to_string();
    let paid_at_str = req.paid_at.to_rfc3339();
    insert_order_header(
        conn,
        NewOrderHeader {
            id: order_id.clone(),
            order_no,
            client_order_id: &req.client_order_id,
            session_id: &req.session_id,
            business_date,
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
    insert_order_lines(conn, &order_id, lines, line_discounts, line_taxes).await?;
    insert_payment_and_event(
        conn,
        &order_id,
        &req.payment_method,
        net_sum,
        &req.actor_id,
        &paid_at_str,
    )
    .await?;
    enqueue_sync_event(
        conn,
        "ORDER",
        &order_id,
        json!({ "order_id": order_id, "order_no": order_no, "net_total": net_sum }),
        &paid_at_str,
    )
    .await?;
    if let Some(ref cart_id) = req.parked_cart_id {
        let sql = "UPDATE parked_carts SET status = 'CONVERTED', updated_at = $1 WHERE id = $2";
        conn.execute(Statement::from_sql_and_values(
            DatabaseBackend::Sqlite,
            sql,
            [paid_at_str.into(), cart_id.clone().into()],
        ))
        .await?;
    }
    Ok(order_id)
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
    let delta_gross = (new_unit - item.unit_price_snapshot) * item.quantity;
    if delta_gross < 0 {
        return Err(OrderError::InvalidCheckout("Downgrade edits must use refund flow".into()));
    }
    let delta_tax = (delta_gross * item.tax_rate_snapshot_bps + 5_000) / 10_000;
    apply_order_edit_updates(&txn, ord, item, new_unit, delta_gross, delta_tax, req).await?;
    txn.commit().await?;
    load_order_snapshot(db, order_id).await
}

async fn apply_order_edit_updates<C: ConnectionTrait>(
    conn: &C,
    ord: orders::Model,
    item: order_items::Model,
    new_unit: i64,
    delta_gross: i64,
    delta_tax: i64,
    req: OrderEditRequest,
) -> Result<(), OrderError> {
    let order_id = ord.id.clone();
    let delta_net = delta_gross + delta_tax;
    let mut active_item: order_items::ActiveModel = item.into();
    active_item.unit_price_snapshot = Set(new_unit);
    active_item.modifiers_snapshot_json = Set(req.new_modifiers_snapshot_json);
    active_item.tax_amount = Set(active_item.tax_amount.unwrap() + delta_tax);
    active_item.net_line_total = Set(active_item.net_line_total.unwrap() + delta_gross);
    active_item.update(conn).await?;

    let mut active_ord: orders::ActiveModel = ord.into();
    active_ord.gross_total = Set(active_ord.gross_total.unwrap() + delta_gross);
    active_ord.tax_total = Set(active_ord.tax_total.unwrap() + delta_tax);
    active_ord.net_total = Set(active_ord.net_total.unwrap() + delta_net);
    active_ord.update(conn).await?;

    let last = order_events::Entity::find()
        .filter(order_events::Column::OrderId.eq(&order_id))
        .order_by_desc(order_events::Column::CreatedAt)
        .order_by_desc(order_events::Column::Id)
        .one(conn)
        .await?;
    let payload = json!({ "item_id": req.order_item_id, "delta_net": delta_net }).to_string();
    let event_hash = next_chain_hash(last.as_ref().map(|r| r.event_hash.as_str()), &payload);
    order_events::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        order_id: Set(order_id),
        event_type: Set("ORDER_EDITED".to_string()),
        actor_id: Set(req.actor_id),
        payload_json: Set(payload),
        prev_hash: Set(last.map(|r| r.event_hash)),
        event_hash: Set(event_hash),
        created_at: Set(req.edited_at.to_rfc3339()),
    }
    .insert(conn)
    .await?;
    Ok(())
}
