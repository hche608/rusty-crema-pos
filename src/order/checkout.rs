use super::{
    error::OrderError,
    models::{CreateOrderRequest, OrderEditRequest, OrderSnapshot, ParkCartRequest},
};
use crate::{
    entities::{
        daily_sequences, order_events, order_items, order_payments, orders, parked_carts,
        pos_sessions,
    },
    shared::{compute_event_hash, Cents, TaxBps},
};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    QueryOrder, Set, TransactionTrait,
};
use uuid::Uuid;

/// Creates or updates a `parked_carts` draft with optimistic concurrency (`expected_version`).
pub async fn upsert_parked_cart(
    db: &DatabaseConnection,
    req: ParkCartRequest,
) -> Result<parked_carts::Model, OrderError> {
    let now_iso = req.now.to_rfc3339();
    let exp_iso = req.expires_at.to_rfc3339();
    match (req.cart_id, req.expected_version) {
        (Some(id), Some(ver)) => {
            let existing = parked_carts::Entity::find_by_id(id.clone())
                .one(db)
                .await?
                .ok_or_else(|| OrderError::ParkedCartNotFound(id.clone()))?;
            if existing.status != "ACTIVE" {
                return Err(OrderError::ParkedCartNotFound(id));
            }
            if existing.version != ver {
                return Err(OrderError::ParkedCartVersionConflict(id));
            }
            let mut active: parked_carts::ActiveModel = existing.into();
            active.cart_tag = Set(req.cart_tag);
            active.items_snapshot_json = Set(req.items_snapshot_json);
            active.version = Set(ver + 1);
            active.expires_at = Set(exp_iso);
            active.updated_at = Set(now_iso);
            Ok(active.update(db).await?)
        }
        _ => Ok(parked_carts::ActiveModel {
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
        .await?),
    }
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

    let gross: i64 = req.lines.iter().map(|l| l.unit_price.as_i64() * l.quantity).sum();
    let discount = req.discount.as_i64();
    let net = gross - discount;
    let paid_principal: i64 = req.payments.iter().map(|p| p.amount.as_i64()).sum();
    let tips: i64 = req.payments.iter().map(|p| p.tip.as_i64()).sum();
    if paid_principal != net {
        return Err(OrderError::PaymentMismatch { paid: paid_principal, net, tips });
    }

    let order_no = next_daily_order_no(&txn, &session.business_date).await?;
    let order_id = Uuid::now_v7().to_string();
    let paid_iso = req.paid_at.to_rfc3339();
    let total_tax = insert_lines_and_payments(&txn, &order_id, &req, discount, &paid_iso).await?;

    orders::ActiveModel {
        id: Set(order_id.clone()),
        client_order_id: Set(req.client_order_id.clone()),
        order_no: Set(order_no),
        service_type: Set(req.service_type),
        table_number: Set(req.table_number),
        session_id: Set(session.id.clone()),
        actor_id: Set(req.actor_id.clone()),
        customer_id: Set(req.customer_id),
        business_date: Set(session.business_date.clone()),
        order_status: Set("PAID".into()),
        fulfillment_status: Set("IN_PROGRESS".into()),
        gross_amount_cents: Set(gross),
        discount_amount_cents: Set(discount),
        adjustment_amount_cents: Set(0),
        refunded_amount_cents: Set(0),
        net_amount_cents: Set(net),
        tax_amount_cents: Set(total_tax),
        tip_amount_cents: Set(tips),
        paid_at: Set(paid_iso.clone()),
        brewing_started_at: Set(None),
        ready_at: Set(None),
        version: Set(1),
    }
    .insert(&txn)
    .await?;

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
    let order = orders::Entity::find_by_id(req.order_id.clone())
        .one(&txn)
        .await?
        .ok_or_else(|| OrderError::OrderNotFound(req.order_id.clone()))?;
    let item = order_items::Entity::find_by_id(req.item_id.clone())
        .one(&txn)
        .await?
        .ok_or_else(|| OrderError::OrderItemNotFound(req.item_id.clone()))?;
    if item.prepared_quantity > 0 || order.fulfillment_status == "COMPLETED" {
        return Err(OrderError::OrderEditAfterPreparation(req.item_id));
    }

    let delta = req.surcharge.as_i64();
    let tax_delta = TaxBps::new(item.tax_rate_bps).extract_inclusive_tax(req.surcharge).as_i64();
    let edited_iso = req.edited_at.to_rfc3339();

    let mut item_active: order_items::ActiveModel = item.into();
    item_active.net_line_amount_cents = Set(item_active.net_line_amount_cents.unwrap() + delta);
    item_active.tax_amount_cents = Set(item_active.tax_amount_cents.unwrap() + tax_delta);
    item_active.modifiers_snapshot_json = Set(req.updated_modifiers_json);
    item_active.update(&txn).await?;

    if delta > 0 {
        order_payments::ActiveModel {
            id: Set(Uuid::now_v7().to_string()),
            order_id: Set(order.id.clone()),
            payment_method: Set(req.payment_method),
            amount_cents: Set(delta),
            tip_amount_cents: Set(0),
            rounding_adjustment_cents: Set(0),
            external_ref_no: Set(None),
            parent_payment_id: Set(None),
            created_at: Set(edited_iso.clone()),
        }
        .insert(&txn)
        .await?;
    }

    let mut ord_active: orders::ActiveModel = order.clone().into();
    ord_active.adjustment_amount_cents = Set(order.adjustment_amount_cents + delta);
    ord_active.net_amount_cents = Set(order.net_amount_cents + delta);
    ord_active.tax_amount_cents = Set(order.tax_amount_cents + tax_delta);
    ord_active.version = Set(order.version + 1);
    ord_active.update(&txn).await?;

    append_chained_event(&txn, &order.session_id, &order.id, &order.business_date, &req.actor_id, &req.idempotency_key, "ORDER_EDITED", delta, None, &edited_iso).await?;
    txn.commit().await?;
    load_snapshot(db, &order.id).await
}

pub(crate) async fn load_snapshot<C: ConnectionTrait>(conn: &C, order_id: &str) -> Result<OrderSnapshot, OrderError> {
    let order = orders::Entity::find_by_id(order_id.to_string()).one(conn).await?.ok_or_else(|| OrderError::OrderNotFound(order_id.to_string()))?;
    let items = order_items::Entity::find().filter(order_items::Column::OrderId.eq(order_id)).all(conn).await?;
    let payments = order_payments::Entity::find().filter(order_payments::Column::OrderId.eq(order_id)).all(conn).await?;
    Ok(OrderSnapshot { order, items, payments })
}

pub(crate) async fn append_chained_event<C: ConnectionTrait>(
    conn: &C,
    session_id: &str,
    order_id: &str,
    business_date: &str,
    actor_id: &str,
    idem_key: &str,
    event_type: &str,
    delta: i64,
    reason: Option<String>,
    created_at: &str,
) -> Result<(), OrderError> {
    let last = order_events::Entity::find()
        .filter(order_events::Column::SessionId.eq(session_id))
        .order_by_desc(order_events::Column::SessionSeq)
        .one(conn)
        .await?;
    let (seq, prev_hash) = last.map_or((1, "GENESIS".to_string()), |e| (e.session_seq + 1, e.event_hash));
    let hash = compute_event_hash(session_id, seq, idem_key, event_type, delta, &prev_hash);
    order_events::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        idempotency_key: Set(idem_key.to_string()),
        order_id: Set(order_id.to_string()),
        session_id: Set(session_id.to_string()),
        session_seq: Set(seq),
        event_type: Set(event_type.to_string()),
        amount_delta_cents: Set(delta),
        business_date: Set(business_date.to_string()),
        actor_id: Set(actor_id.to_string()),
        prev_event_hash: Set(prev_hash),
        event_hash: Set(hash),
        reason: Set(reason),
        created_at: Set(created_at.to_string()),
    }
    .insert(conn)
    .await?;
    Ok(())
}

async fn next_daily_order_no<C: ConnectionTrait>(conn: &C, business_date: &str) -> Result<i64, OrderError> {
    if let Some(seq) = daily_sequences::Entity::find_by_id(business_date.to_string()).one(conn).await? {
        let next = seq.last_seq + 1;
        let mut active: daily_sequences::ActiveModel = seq.into();
        active.last_seq = Set(next);
        active.update(conn).await?;
        Ok(next)
    } else {
        daily_sequences::ActiveModel { business_date: Set(business_date.to_string()), last_seq: Set(1) }.insert(conn).await?;
        Ok(1)
    }
}

async fn insert_lines_and_payments<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
    req: &CreateOrderRequest,
    discount: i64,
    paid_iso: &str,
) -> Result<i64, OrderError> {
    let mut total_tax = 0_i64;
    for (idx, line) in req.lines.iter().enumerate() {
        let line_gross = line.unit_price.as_i64() * line.quantity;
        let alloc_disc = if idx == 0 { discount } else { 0 };
        let line_net = line_gross - alloc_disc;
        let line_tax = line.tax_rate.extract_inclusive_tax(Cents::new(line_net)).as_i64();
        total_tax += line_tax;
        order_items::ActiveModel {
            id: Set(Uuid::now_v7().to_string()),
            order_id: Set(order_id.to_string()),
            parent_combo_item_id: Set(None),
            product_id: Set(line.product_id.clone()),
            product_name_snapshot: Set(line.product_name.clone()),
            effective_prep_station: Set(line.prep_station.clone()),
            dining_option: Set(line.dining_option.clone()),
            course_no: Set(1),
            fire_status: Set("FIRED".into()),
            fired_at: Set(Some(paid_iso.to_string())),
            unit_price_cents: Set(line.unit_price.as_i64()),
            allocated_discount_cents: Set(alloc_disc),
            net_line_amount_cents: Set(line_net),
            cost_snapshot_cents: Set(line.estimated_cost.as_i64()),
            tax_rate_bps: Set(line.tax_rate.0),
            tax_amount_cents: Set(line_tax),
            quantity: Set(line.quantity),
            printed_quantity: Set(0),
            prepared_quantity: Set(0),
            refunded_quantity: Set(0),
            allergy_alert: Set(None),
            kitchen_note: Set(None),
            modifiers_snapshot_json: Set(line.modifiers_json.clone()),
            customization_signature: Set(line.signature.clone()),
        }
        .insert(conn)
        .await?;
    }
    for pay in &req.payments {
        order_payments::ActiveModel {
            id: Set(Uuid::now_v7().to_string()),
            order_id: Set(order_id.to_string()),
            payment_method: Set(pay.method.clone()),
            amount_cents: Set(pay.amount.as_i64()),
            tip_amount_cents: Set(pay.tip.as_i64()),
            rounding_adjustment_cents: Set(0),
            external_ref_no: Set(pay.external_ref_no.clone()),
            parent_payment_id: Set(None),
            created_at: Set(paid_iso.to_string()),
        }
        .insert(conn)
        .await?;
    }
    Ok(total_tax)
}
