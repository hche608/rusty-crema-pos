use super::{
    checkout::{append_chained_event, load_snapshot},
    error::OrderError,
    models::{OrderSnapshot, RefundOrderRequest},
};
use crate::{
    entities::{order_events, order_payments, orders},
    shared::{Cents, TaxBps},
};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set,
    TransactionTrait,
};
use std::collections::HashMap;
use uuid::Uuid;

/// Refunds an order up to its remaining refundable principal, strictly enforcing:
/// 1. Idempotency via `order_events.idempotency_key`.
/// 2. Original tender priority: `GIFT_CARD` first -> electronic (`EFTPOS`/`CARD`) -> `CASH` last.
/// 3. Every refund row links via `parent_payment_id` and never exceeds that tender's remaining net.
pub async fn refund_order(
    db: &DatabaseConnection,
    req: RefundOrderRequest,
) -> Result<OrderSnapshot, OrderError> {
    if order_events::Entity::find()
        .filter(order_events::Column::IdempotencyKey.eq(&req.idempotency_key))
        .one(db)
        .await?
        .is_some()
    {
        return load_snapshot(db, &req.order_id).await;
    }

    let requested = req.refund_amount.as_i64();
    if requested <= 0 {
        return Err(OrderError::Validation("Refund amount must be positive".into()));
    }

    let txn = db.begin().await?;
    let order = orders::Entity::find_by_id(req.order_id.clone())
        .one(&txn)
        .await?
        .ok_or_else(|| OrderError::OrderNotFound(req.order_id.clone()))?;

    if requested > order.net_amount_cents {
        return Err(OrderError::RefundExceedsBalance {
            requested,
            available: order.net_amount_cents,
        });
    }

    let payments = order_payments::Entity::find()
        .filter(order_payments::Column::OrderId.eq(&order.id))
        .all(&txn)
        .await?;

    let refunded_iso = req.refunded_at.to_rfc3339();
    allocate_tender_refunds(&txn, &order.id, &payments, requested, &refunded_iso).await?;

    let tax_refund = TaxBps::new(1500)
        .extract_inclusive_tax(Cents::new(requested))
        .as_i64();
    let new_net = order.net_amount_cents - requested;
    let new_status = if new_net == 0 { "REFUNDED" } else { "PARTIALLY_REFUNDED" };

    let mut active: orders::ActiveModel = order.clone().into();
    active.refunded_amount_cents = Set(order.refunded_amount_cents + requested);
    active.net_amount_cents = Set(new_net);
    active.tax_amount_cents = Set((order.tax_amount_cents - tax_refund).max(0));
    active.order_status = Set(new_status.into());
    active.version = Set(order.version + 1);
    active.update(&txn).await?;

    append_chained_event(
        &txn,
        &order.session_id,
        &order.id,
        &order.business_date,
        &req.actor_id,
        &req.idempotency_key,
        "ORDER_REFUNDED",
        -requested,
        Some(req.reason),
        &refunded_iso,
    )
    .await?;

    txn.commit().await?;
    load_snapshot(db, &order.id).await
}

async fn allocate_tender_refunds<C: sea_orm::ConnectionTrait>(
    conn: &C,
    order_id: &str,
    payments: &[order_payments::Model],
    mut remaining_to_refund: i64,
    refunded_iso: &str,
) -> Result<(), OrderError> {
    let mut already_refunded: HashMap<String, i64> = HashMap::new();
    for p in payments {
        if let Some(parent_id) = &p.parent_payment_id {
            *already_refunded.entry(parent_id.clone()).or_insert(0) += -p.amount_cents;
        }
    }

    let mut primaries: Vec<&order_payments::Model> =
        payments.iter().filter(|p| p.parent_payment_id.is_none()).collect();
    primaries.sort_by_key(|p| tender_refund_priority(&p.payment_method));

    for primary in primaries {
        if remaining_to_refund == 0 {
            break;
        }
        let used = already_refunded.get(&primary.id).copied().unwrap_or(0);
        let available = primary.amount_cents - used;
        if available <= 0 {
            continue;
        }
        let slice = available.min(remaining_to_refund);
        remaining_to_refund -= slice;

        order_payments::ActiveModel {
            id: Set(Uuid::now_v7().to_string()),
            order_id: Set(order_id.to_string()),
            payment_method: Set(primary.payment_method.clone()),
            amount_cents: Set(-slice),
            tip_amount_cents: Set(0),
            rounding_adjustment_cents: Set(0),
            external_ref_no: Set(None),
            parent_payment_id: Set(Some(primary.id.clone())),
            created_at: Set(refunded_iso.to_string()),
        }
        .insert(conn)
        .await?;
    }
    Ok(())
}

const fn tender_refund_priority(method: &str) -> u8 {
    match method.as_bytes() {
        b"GIFT_CARD" => 0,
        b"CASH" => 2,
        _ => 1,
    }
}
