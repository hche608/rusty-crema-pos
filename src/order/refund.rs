use super::{
    error::OrderError,
    ledger::{append_order_event, update_session_expected_cash},
    models::{OrderSnapshot, RefundOrderRequest},
    repository::load_order_snapshot,
};
use crate::{
    entities::{order_events, order_items, order_payments, orders, pos_sessions},
    shared::{compute_cumulative_refund, Cents},
};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set,
    TransactionTrait,
};
use serde_json::json;
use uuid::Uuid;

pub async fn refund_order(
    db: &DatabaseConnection,
    req: RefundOrderRequest,
) -> Result<OrderSnapshot, OrderError> {
    let txn = db.begin().await?;
    let existing_ev = order_events::Entity::find()
        .filter(order_events::Column::IdempotencyKey.eq(&req.idempotency_key))
        .one(&txn)
        .await?;
    if existing_ev.is_some() {
        txn.commit().await?;
        return load_order_snapshot(db, &req.order_id).await;
    }

    let snap = load_order_snapshot(&txn, &req.order_id).await?;
    let mut refund_delta = 0_i64;
    for line_req in &req.lines {
        let item = snap
            .items
            .iter()
            .find(|i| i.id == line_req.item_id)
            .ok_or_else(|| OrderError::OrderItemNotFound(line_req.item_id.clone()))?;
        let new_cum_qty = item.refunded_quantity + line_req.refund_qty;
        if line_req.refund_qty <= 0 || new_cum_qty > item.quantity {
            return Err(OrderError::RefundExceedsBalance {
                requested_cents: line_req.refund_qty,
                remaining_cents: item.quantity - item.refunded_quantity,
            });
        }

        let delta = compute_cumulative_refund(
            Cents::new(item.net_line_amount_cents),
            item.quantity,
            new_cum_qty,
            Cents::new(item.refunded_amount_cents),
        )
        .as_i64();
        refund_delta += delta;

        let new_cum_amt = item.refunded_amount_cents + delta;
        let mut active_item: order_items::ActiveModel = item.clone().into();
        active_item.refunded_quantity = Set(new_cum_qty);
        active_item.refunded_amount_cents = Set(new_cum_amt);
        active_item.update(&txn).await?;
    }

    let remaining = snap.order.net_amount_cents;
    if refund_delta <= 0 || refund_delta > remaining {
        return Err(OrderError::RefundExceedsBalance {
            requested_cents: refund_delta,
            remaining_cents: remaining,
        });
    }

    let refund_method = choose_original_refund_method(&snap.payments, refund_delta);
    let refunded_iso = req.refunded_at.to_rfc3339();
    order_payments::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        order_id: Set(snap.order.id.clone()),
        payment_method: Set(refund_method.clone()),
        amount_cents: Set(-refund_delta),
        tip_cents: Set(0),
        rounding_adjustment_cents: Set(0),
        external_ref_no: Set(None),
        paid_at: Set(refunded_iso.clone()),
    }
    .insert(&txn)
    .await?;

    let order_id = snap.order.id.clone();
    let session_id = snap.order.session_id.clone();
    let next_refunded = snap.order.refunded_amount_cents + refund_delta;
    let next_net = snap.order.net_amount_cents - refund_delta;
    let next_status = if next_net == 0 { "REFUNDED" } else { "PARTIALLY_REFUNDED" };
    let mut active_ord: orders::ActiveModel = snap.order.into();
    active_ord.refunded_amount_cents = Set(next_refunded);
    active_ord.net_amount_cents = Set(next_net);
    active_ord.status = Set(next_status.to_string());
    active_ord.update(&txn).await?;

    if refund_method == "CASH" {
        if let Some(sess) = pos_sessions::Entity::find_by_id(session_id.clone()).one(&txn).await? {
            update_session_expected_cash(&txn, sess, -refund_delta).await?;
        }
    }

    append_order_event(
        &txn,
        &session_id,
        &order_id,
        &req.idempotency_key,
        &req.actor_id,
        "ORDER_REFUNDED",
        -refund_delta,
        &json!({ "method": refund_method, "reason": req.reason }).to_string(),
        &refunded_iso,
    )
    .await?;

    txn.commit().await?;
    load_order_snapshot(db, &order_id).await
}

fn choose_original_refund_method(payments: &[order_payments::Model], needed: i64) -> String {
    for preferred in ["EFTPOS", "GIFT_CARD", "CASH"] {
        let net_method_paid: i64 = payments
            .iter()
            .filter(|p| p.payment_method == preferred)
            .map(|p| p.amount_cents)
            .sum();
        if net_method_paid >= needed {
            return preferred.to_string();
        }
    }
    payments
        .first()
        .map_or_else(|| "CASH".to_string(), |p| p.payment_method.clone())
}
