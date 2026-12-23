use super::{
    error::OrderError,
    models::{CheckoutLineInput, CheckoutPaymentInput},
    repository::load_latest_session_event,
};
use crate::{
    entities::{order_events, order_items, order_payments, orders, pos_sessions},
    shared::{compute_event_hash, Cents},
};
use sea_orm::{ActiveModelTrait, ConnectionTrait, Set};
use uuid::Uuid;

pub struct NewOrderHeader<'a> {
    pub id: String,
    pub order_no: i64,
    pub client_order_id: &'a str,
    pub session_id: &'a str,
    pub business_date: &'a str,
    pub customer_id: Option<String>,
    pub service_type: &'a str,
    pub table_number: Option<String>,
    pub gross: i64,
    pub discount: i64,
    pub adjustment: i64,
    pub net: i64,
    pub tax: i64,
    pub tip: i64,
    pub paid_at_iso: &'a str,
}

pub async fn insert_order_header<C: ConnectionTrait>(
    conn: &C,
    hdr: NewOrderHeader<'_>,
) -> Result<orders::Model, OrderError> {
    Ok(orders::ActiveModel {
        id: Set(hdr.id),
        order_no: Set(hdr.order_no),
        client_order_id: Set(hdr.client_order_id.to_string()),
        session_id: Set(hdr.session_id.to_string()),
        business_date: Set(hdr.business_date.to_string()),
        customer_id: Set(hdr.customer_id),
        service_type: Set(hdr.service_type.to_string()),
        table_number: Set(hdr.table_number),
        status: Set("PAID".to_string()),
        fulfillment_status: Set("IN_PROGRESS".to_string()),
        gross_amount_cents: Set(hdr.gross),
        discount_amount_cents: Set(hdr.discount),
        adjustment_amount_cents: Set(hdr.adjustment),
        refunded_amount_cents: Set(0),
        net_amount_cents: Set(hdr.net),
        tax_amount_cents: Set(hdr.tax),
        tip_amount_cents: Set(hdr.tip),
        paid_at: Set(hdr.paid_at_iso.to_string()),
        brewing_started_at: Set(None),
        ready_at: Set(None),
    }
    .insert(conn)
    .await?)
}

pub async fn insert_order_lines<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
    lines: &[CheckoutLineInput],
    line_discounts: &[Cents],
    fired_at_iso: &str,
) -> Result<(), OrderError> {
    for (line, disc) in lines.iter().zip(line_discounts.iter()) {
        let gross = line.unit_price.as_i64() * line.quantity;
        let net = gross - disc.as_i64();
        let tax = line.tax_rate.extract_inclusive_tax(Cents::new(net)).as_i64();
        order_items::ActiveModel {
            id: Set(Uuid::now_v7().to_string()),
            order_id: Set(order_id.to_string()),
            product_id: Set(line.product_id.clone()),
            product_name_snapshot: Set(line.product_name.clone()),
            effective_prep_station: Set(line.prep_station.clone()),
            dining_option: Set(line.dining_option.clone()),
            course_no: Set(1),
            fire_status: Set("FIRED".to_string()),
            fired_at: Set(Some(fired_at_iso.to_string())),
            unit_price_snapshot_cents: Set(line.unit_price.as_i64()),
            cost_snapshot_cents: Set(line.estimated_cost.as_i64()),
            tax_rate_bps: Set(line.tax_rate.0),
            quantity: Set(line.quantity),
            prepared_quantity: Set(0),
            printed_quantity: Set(0),
            refunded_quantity: Set(0),
            discount_amount_cents: Set(disc.as_i64()),
            net_line_amount_cents: Set(net),
            tax_amount_cents: Set(tax),
            refunded_amount_cents: Set(0),
            modifiers_snapshot_json: Set(line.modifiers_json.clone()),
            item_signature: Set(line.signature.clone()),
            allergy_alert: Set(None),
            kitchen_note: Set(None),
        }
        .insert(conn)
        .await?;
    }
    Ok(())
}

pub async fn insert_order_payments<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
    payments: &[CheckoutPaymentInput],
    cash_rounding_cents: i64,
    paid_at_iso: &str,
) -> Result<(), OrderError> {
    for p in payments {
        order_payments::ActiveModel {
            id: Set(Uuid::now_v7().to_string()),
            order_id: Set(order_id.to_string()),
            payment_method: Set(p.method.clone()),
            amount_cents: Set(p.amount.as_i64()),
            tip_cents: Set(p.tip.as_i64()),
            rounding_adjustment_cents: Set(cash_rounding_cents),
            external_ref_no: Set(p.external_ref_no.clone()),
            paid_at: Set(paid_at_iso.to_string()),
        }
        .insert(conn)
        .await?;
    }
    Ok(())
}

pub async fn update_session_expected_cash<C: ConnectionTrait>(
    conn: &C,
    session: pos_sessions::Model,
    cash_delta: i64,
) -> Result<(), OrderError> {
    if cash_delta == 0 {
        return Ok(());
    }
    let next = session.expected_cash_cents + cash_delta;
    let mut active: pos_sessions::ActiveModel = session.into();
    active.expected_cash_cents = Set(next);
    active.update(conn).await?;
    Ok(())
}

pub async fn append_order_event<C: ConnectionTrait>(
    conn: &C,
    session_id: &str,
    order_id: &str,
    idempotency_key: &str,
    actor_id: &str,
    event_type: &str,
    amount_delta_cents: i64,
    payload_json: &str,
    created_at_iso: &str,
) -> Result<(), OrderError> {
    let prev = load_latest_session_event(conn, session_id).await?;
    let (seq, prev_hash) = match prev {
        Some(ev) => (ev.session_seq + 1, ev.event_hash),
        None => (1, "GENESIS".to_string()),
    };
    let hash = compute_event_hash(
        session_id,
        seq,
        idempotency_key,
        event_type,
        amount_delta_cents,
        &prev_hash,
    );
    order_events::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        session_id: Set(session_id.to_string()),
        session_seq: Set(seq),
        order_id: Set(order_id.to_string()),
        idempotency_key: Set(idempotency_key.to_string()),
        actor_id: Set(actor_id.to_string()),
        event_type: Set(event_type.to_string()),
        amount_delta_cents: Set(amount_delta_cents),
        payload_json: Set(payload_json.to_string()),
        prev_event_hash: Set(prev_hash),
        event_hash: Set(hash),
        created_at: Set(created_at_iso.to_string()),
    }
    .insert(conn)
    .await?;
    Ok(())
}
