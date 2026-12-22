use super::{
    error::OrderError,
    models::{CreateOrderRequest, OrderEditRequest, OrderSnapshot, ParkCartRequest},
    storage::{
        append_chained_event, apply_edit_updates, insert_lines_and_payments, insert_order_header,
        load_snapshot, next_daily_order_no, validate_checkout_totals,
    },
};
use crate::{
    entities::{order_items, orders, parked_carts, pos_sessions},
    shared::TaxBps,
};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set,
    TransactionTrait,
};
use uuid::Uuid;

/// Creates or updates a `parked_carts` draft with optimistic concurrency (`expected_version`).
pub async fn upsert_parked_cart(
    db: &DatabaseConnection,
    req: ParkCartRequest,
) -> Result<parked_carts::Model, OrderError> {
    let now_iso = req.now.to_rfc3339();
    let exp_iso = req.expires_at.to_rfc3339();
    if let (Some(id), Some(ver)) = (req.cart_id, req.expected_version) {
        let existing = parked_carts::Entity::find_by_id(id.clone())
            .one(db)
            .await?
            .filter(|c| c.status == "ACTIVE")
            .ok_or_else(|| OrderError::ParkedCartNotFound(id.clone()))?;
        if existing.version != ver {
            return Err(OrderError::ParkedCartVersionConflict(id));
        }
        let mut active: parked_carts::ActiveModel = existing.into();
        active.cart_tag = Set(req.cart_tag);
        active.items_snapshot_json = Set(req.items_snapshot_json);
        active.version = Set(ver + 1);
        active.expires_at = Set(exp_iso);
        active.updated_at = Set(now_iso);
        return Ok(active.update(db).await?);
    }
    Ok(parked_carts::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        cart_tag: Set(req.cart_tag),
        terminal_id: Set(req.terminal_id),
        customer_id: Set(req.customer_id),
        items_snapshot_json: Set(req.items_snapshot_json),
        status: Set("ACTIVE".into()),
        version: Set(1),
        expires_at: Set(exp_iso),
        updated_at: Set(now_iso),
    }
    .insert(db)
    .await?)
}

/// Idempotently creates an immutable order snapshot (`client_order_id` unique) and appends
/// a session-chained `ORDER_PAID` event.
pub async fn create_order(
    db: &DatabaseConnection,
    req: CreateOrderRequest,
) -> Result<OrderSnapshot, OrderError> {
    if let Some(existing) = orders::Entity::find()
        .filter(orders::Column::ClientOrderId.eq(&req.client_order_id))
        .one(db)
        .await?
    {
        return load_snapshot(db, &existing.id).await;
    }

    let txn = db.begin().await?;
    let session = pos_sessions::Entity::find_by_id(req.session_id.clone())
        .one(&txn)
        .await?
        .filter(|s| s.status == "OPEN")
        .ok_or_else(|| OrderError::SessionNotOpen(req.session_id.clone()))?;

    let (gross, discount, net, tips) = validate_checkout_totals(&req)?;
    let order_no = next_daily_order_no(&txn, &session.business_date).await?;
    let order_id = Uuid::now_v7().to_string();
    let paid_iso = req.paid_at.to_rfc3339();
    let total_tax = insert_lines_and_payments(&txn, &order_id, &req, discount, &paid_iso).await?;

    insert_order_header(&txn, &order_id, order_no, &session.id, &session.business_date, &req, gross, discount, net, total_tax, tips, &paid_iso).await?;
    let idem = format!("ord-paid-{}", req.client_order_id);
    append_chained_event(&txn, &session.id, &order_id, &session.business_date, &req.actor_id, &idem, "ORDER_PAID", net, None, &paid_iso).await?;
    txn.commit().await?;
    load_snapshot(db, &order_id).await
}

/// Applies a pre-completion modifier/spec surcharge (`surcharge >= 0`) to an unprepared item.
pub async fn edit_order_before_completion(
    db: &DatabaseConnection,
    req: OrderEditRequest,
) -> Result<OrderSnapshot, OrderError> {
    if req.surcharge.as_i64() < 0 {
        return Err(OrderError::NegativeOrderEditDelta);
    }
    let txn = db.begin().await?;
    let order = orders::Entity::find_by_id(req.order_id.clone()).one(&txn).await?.ok_or_else(|| OrderError::OrderNotFound(req.order_id.clone()))?;
    let item = order_items::Entity::find_by_id(req.item_id.clone()).one(&txn).await?.ok_or_else(|| OrderError::OrderItemNotFound(req.item_id.clone()))?;
    if item.prepared_quantity > 0 || order.fulfillment_status == "COMPLETED" {
        return Err(OrderError::OrderEditAfterPreparation(req.item_id));
    }

    let delta = req.surcharge.as_i64();
    let tax_delta = TaxBps::new(item.tax_rate_bps).extract_inclusive_tax(req.surcharge).as_i64();
    let edited_iso = req.edited_at.to_rfc3339();
    apply_edit_updates(&txn, &order, item, delta, tax_delta, &req, &edited_iso).await?;
    append_chained_event(&txn, &order.session_id, &order.id, &order.business_date, &req.actor_id, &req.idempotency_key, "ORDER_EDITED", delta, None, &edited_iso).await?;
    txn.commit().await?;
    load_snapshot(db, &order.id).await
}
