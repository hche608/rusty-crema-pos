use super::error::OrderError;
use super::models::CheckoutLine;
use crate::entities::{order_events, order_items, order_payments, orders, sync_outbox};
use crate::shared::{next_chain_hash, Cents, TaxBps};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, Set, Statement,
};
use serde_json::{json, Value};
use uuid::Uuid;

pub struct NewOrderHeader<'a> {
    pub id: String,
    pub order_no: i64,
    pub client_order_id: &'a str,
    pub session_id: &'a str,
    pub business_date: &'a str,
    pub service_type: &'a str,
    pub table_number: Option<String>,
    pub gross: i64,
    pub discount: i64,
    pub tax: i64,
    pub net: i64,
    pub paid_at: &'a str,
    pub customer_id: Option<String>,
}

pub async fn next_order_number<C: ConnectionTrait>(
    conn: &C,
    business_date: &str,
) -> Result<i64, OrderError> {
    let backend = conn.get_database_backend();
    let sql = "INSERT INTO daily_sequences (business_date, last_order_no) VALUES ($1, 1) \
               ON CONFLICT(business_date) DO UPDATE SET last_order_no = daily_sequences.last_order_no + 1 \
               RETURNING last_order_no";
    let stmt = Statement::from_sql_and_values(backend, sql, [business_date.into()]);
    let row = conn
        .query_one(stmt)
        .await?
        .ok_or_else(|| OrderError::InvalidCheckout("Failed to allocate order sequence".into()))?;
    row.try_get("", "last_order_no")
        .map_err(OrderError::Database)
}

pub async fn insert_order_header<C: ConnectionTrait>(
    conn: &C,
    hdr: NewOrderHeader<'_>,
) -> Result<(), OrderError> {
    orders::ActiveModel {
        id: Set(hdr.id),
        order_no: Set(hdr.order_no),
        client_order_id: Set(hdr.client_order_id.to_string()),
        session_id: Set(hdr.session_id.to_string()),
        business_date: Set(hdr.business_date.to_string()),
        service_type: Set(hdr.service_type.to_string()),
        table_number: Set(hdr.table_number),
        status: Set("PAID".to_string()),
        gross_total: Set(hdr.gross),
        discount_total: Set(hdr.discount),
        tax_total: Set(hdr.tax),
        net_total: Set(hdr.net),
        refunded_total: Set(0),
        paid_at: Set(hdr.paid_at.to_string()),
        customer_id: Set(hdr.customer_id),
    }
    .insert(conn)
    .await?;
    Ok(())
}

pub async fn insert_order_lines<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
    lines: &[CheckoutLine],
    line_discounts: &[Cents],
    line_taxes: &[Cents],
) -> Result<(), OrderError> {
    for (idx, line) in lines.iter().enumerate() {
        let line_gross = line.unit_price.0.saturating_mul(line.quantity);
        let net_line = line_gross.saturating_sub(line_discounts[idx].0);
        order_items::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            order_id: Set(order_id.to_string()),
            product_id: Set(line.product_id.clone()),
            product_name_snapshot: Set(line.product_name.clone()),
            unit_price_snapshot: Set(line.unit_price.0),
            tax_rate_snapshot_bps: Set(TaxBps::new(line.tax_rate_bps.0)?.0),
            quantity: Set(line.quantity),
            prepared_quantity: Set(0),
            printed_quantity: Set(0),
            refunded_quantity: Set(0),
            modifiers_snapshot_json: Set(line.modifiers_snapshot_json.clone()),
            discount_amount: Set(line_discounts[idx].0),
            tax_amount: Set(line_taxes[idx].0),
            net_line_total: Set(net_line),
            prep_station: Set(line.prep_station.clone()),
            course_number: Set(line.course_number),
            course_status: Set(line.course_status.clone()),
        }
        .insert(conn)
        .await?;
    }
    Ok(())
}

pub async fn insert_payment_and_event<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
    payment_method: &str,
    net_amount: i64,
    actor_id: &str,
    created_at: &str,
) -> Result<(), OrderError> {
    order_payments::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        order_id: Set(order_id.to_string()),
        payment_method: Set(payment_method.to_string()),
        amount: Set(net_amount),
        status: Set("CAPTURED".to_string()),
        created_at: Set(created_at.to_string()),
    }
    .insert(conn)
    .await?;

    let payload = json!({ "order_id": order_id, "net_total": net_amount }).to_string();
    let event_hash = next_chain_hash(None, &payload);
    order_events::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        order_id: Set(order_id.to_string()),
        event_type: Set("ORDER_PAID".to_string()),
        actor_id: Set(actor_id.to_string()),
        payload_json: Set(payload),
        prev_hash: Set(None),
        event_hash: Set(event_hash),
        created_at: Set(created_at.to_string()),
    }
    .insert(conn)
    .await?;
    Ok(())
}

pub async fn enqueue_sync_event<C: ConnectionTrait>(
    conn: &C,
    entity_type: &str,
    entity_id: &str,
    payload: Value,
    created_at: &str,
) -> Result<(), OrderError> {
    sync_outbox::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        entity_type: Set(entity_type.to_string()),
        entity_id: Set(entity_id.to_string()),
        payload_json: Set(payload.to_string()),
        status: Set("PENDING".to_string()),
        retry_count: Set(0),
        created_at: Set(created_at.to_string()),
    }
    .insert(conn)
    .await?;
    Ok(())
}

pub async fn prune_synced_outbox_events<C: ConnectionTrait>(
    conn: &C,
    cutoff_iso: &str,
) -> Result<u64, OrderError> {
    let res = sync_outbox::Entity::delete_many()
        .filter(sync_outbox::Column::Status.eq("SYNCED"))
        .filter(sync_outbox::Column::CreatedAt.lt(cutoff_iso))
        .exec(conn)
        .await?;
    Ok(res.rows_affected)
}
