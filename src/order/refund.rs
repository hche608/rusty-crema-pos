use super::error::OrderError;
use super::ledger::enqueue_sync_event;
use super::models::{OrderSnapshot, RefundLineRequest, RefundOrderRequest};
use super::repository::load_order_snapshot;
use crate::entities::{cash_drawer_movements, order_events, order_items, order_payments, orders};
use crate::loyalty::{refund_gift_card_in_tx, RefundGiftCardRequest};
use crate::shared::{cumulative_refund_delta, next_chain_hash, Cents};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, Set,
    TransactionTrait,
};
use serde_json::json;
use uuid::Uuid;

pub async fn refund_order(
    db: &sea_orm::DatabaseConnection,
    req: RefundOrderRequest,
) -> Result<OrderSnapshot, OrderError> {
    if req.lines.is_empty() {
        return Err(OrderError::InvalidCheckout("Refund lines cannot be empty".into()));
    }
    let txn = db.begin().await?;
    let ord = load_refundable_order(&txn, &req.order_id).await?;
    let total_refund_delta = apply_refund_lines(&txn, &req.order_id, &req.lines).await?;
    validate_refund_cap(&ord, total_refund_delta)?;

    let refunded_at_str = req.refunded_at.to_rfc3339();
    record_refund_settlement(&txn, &ord, &req, total_refund_delta, &refunded_at_str).await?;
    finalize_refund_order_state(&txn, ord, &req, total_refund_delta, &refunded_at_str).await?;

    txn.commit().await?;
    load_order_snapshot(db, &req.order_id).await
}

async fn load_refundable_order<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
) -> Result<orders::Model, OrderError> {
    let ord = orders::Entity::find_by_id(order_id)
        .one(conn)
        .await?
        .ok_or_else(|| OrderError::OrderNotFound(order_id.to_string()))?;
    if ord.status == "VOIDED" {
        return Err(OrderError::OrderNotEditable(ord.id, ord.status));
    }
    Ok(ord)
}

async fn apply_refund_lines<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
    lines: &[RefundLineRequest],
) -> Result<i64, OrderError> {
    let mut total_refund_delta = 0i64;
    for rline in lines {
        if rline.refund_quantity <= 0 {
            return Err(OrderError::InvalidCheckout("Refund quantity must be positive".into()));
        }
        let item = order_items::Entity::find_by_id(&rline.order_item_id)
            .one(conn)
            .await?
            .ok_or_else(|| OrderError::ItemNotFound(rline.order_item_id.clone()))?;
        if item.order_id != order_id {
            return Err(OrderError::ItemNotFound(rline.order_item_id.clone()));
        }
        let next_ref_qty = item.refunded_quantity + rline.refund_quantity;
        if next_ref_qty > item.quantity {
            return Err(OrderError::RefundQuantityExceeded {
                item_id: item.id,
                requested: next_ref_qty,
                available: item.quantity - item.refunded_quantity,
            });
        }
        let line_refundable_total = item.net_line_total + item.tax_amount;
        let delta = cumulative_refund_delta(
            Cents(line_refundable_total),
            item.quantity,
            item.refunded_quantity,
            next_ref_qty,
        )?;
        total_refund_delta += delta.0;

        let mut active_it: order_items::ActiveModel = item.into();
        active_it.refunded_quantity = Set(next_ref_qty);
        active_it.update(conn).await?;
    }
    Ok(total_refund_delta)
}

fn validate_refund_cap(ord: &orders::Model, total_refund_delta: i64) -> Result<(), OrderError> {
    if total_refund_delta <= 0 || ord.refunded_total + total_refund_delta > ord.net_total {
        return Err(OrderError::RefundExceedsNetTotal {
            order_id: ord.id.clone(),
            attempted: ord.refunded_total + total_refund_delta,
            net_total: ord.net_total,
        });
    }
    Ok(())
}

async fn record_refund_settlement<C: ConnectionTrait>(
    conn: &C,
    ord: &orders::Model,
    req: &RefundOrderRequest,
    total_refund_delta: i64,
    refunded_at_str: &str,
) -> Result<(), OrderError> {
    let payments = order_payments::Entity::find()
        .filter(order_payments::Column::OrderId.eq(&req.order_id))
        .all(conn)
        .await?;
    let primary_method = payments
        .first()
        .map(|p| p.payment_method.clone())
        .unwrap_or_else(|| "CASH".to_string());

    order_payments::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        order_id: Set(req.order_id.clone()),
        payment_method: Set(primary_method.clone()),
        amount: Set(-total_refund_delta),
        status: Set("REFUNDED".to_string()),
        created_at: Set(refunded_at_str.to_string()),
    }
    .insert(conn)
    .await?;

    if primary_method == "GIFT_CARD" {
        if let Some(ref card_id) = req.gift_card_id {
            refund_gift_card_in_tx(
                conn,
                RefundGiftCardRequest {
                    card_id: card_id.clone(),
                    order_id: req.order_id.clone(),
                    amount: Cents(total_refund_delta),
                    actor_id: req.actor_id.clone(),
                    refunded_at: refunded_at_str.to_string(),
                },
            )
            .await
            .map_err(|e| OrderError::InvalidCheckout(e.to_string()))?;
        }
    } else if primary_method == "CASH" {
        cash_drawer_movements::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            session_id: Set(ord.session_id.clone()),
            actor_id: Set(req.actor_id.clone()),
            movement_type: Set("CASH_REFUND".to_string()),
            amount: Set(total_refund_delta),
            reason: Set(format!("Order {} refund", ord.order_no)),
            created_at: Set(refunded_at_str.to_string()),
        }
        .insert(conn)
        .await?;
    }
    Ok(())
}

async fn finalize_refund_order_state<C: ConnectionTrait>(
    conn: &C,
    ord: orders::Model,
    req: &RefundOrderRequest,
    total_refund_delta: i64,
    refunded_at_str: &str,
) -> Result<(), OrderError> {
    let next_refunded = ord.refunded_total + total_refund_delta;
    let next_status = if next_refunded >= ord.net_total {
        "REFUNDED"
    } else {
        "PARTIALLY_REFUNDED"
    };
    let mut active_ord: orders::ActiveModel = ord.into();
    active_ord.refunded_total = Set(next_refunded);
    active_ord.status = Set(next_status.to_string());
    active_ord.update(conn).await?;

    append_refund_event(conn, &req.order_id, &req.actor_id, total_refund_delta, refunded_at_str)
        .await?;
    enqueue_sync_event(
        conn,
        "REFUND",
        &req.order_id,
        json!({ "order_id": req.order_id, "refund_delta": total_refund_delta }),
        refunded_at_str,
    )
    .await
}

async fn append_refund_event<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
    actor_id: &str,
    refund_delta: i64,
    created_at: &str,
) -> Result<(), OrderError> {
    let last = order_events::Entity::find()
        .filter(order_events::Column::OrderId.eq(order_id))
        .order_by_desc(order_events::Column::CreatedAt)
        .order_by_desc(order_events::Column::Id)
        .one(conn)
        .await?;
    let payload = json!({ "order_id": order_id, "refund_delta": refund_delta }).to_string();
    let event_hash = next_chain_hash(last.as_ref().map(|r| r.event_hash.as_str()), &payload);
    order_events::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        order_id: Set(order_id.to_string()),
        event_type: Set("ORDER_REFUNDED".to_string()),
        actor_id: Set(actor_id.to_string()),
        payload_json: Set(payload),
        prev_hash: Set(last.map(|r| r.event_hash)),
        event_hash: Set(event_hash),
        created_at: Set(created_at.to_string()),
    }
    .insert(conn)
    .await?;
    Ok(())
}
