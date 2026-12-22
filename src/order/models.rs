use crate::{
    entities::{order_items, order_payments, orders},
    shared::{Cents, TaxBps},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParkCartRequest {
    pub cart_id: Option<String>,
    pub expected_version: Option<i64>,
    pub cart_tag: String,
    pub terminal_id: String,
    pub customer_id: Option<String>,
    pub items_snapshot_json: String,
    pub expires_at: DateTime<Utc>,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckoutLineInput {
    pub product_id: String,
    pub product_name: String,
    pub prep_station: String,
    pub dining_option: String,
    pub unit_price: Cents,
    pub estimated_cost: Cents,
    pub tax_rate: TaxBps,
    pub quantity: i64,
    pub modifiers_json: String,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckoutPaymentInput {
    pub method: String,
    pub amount: Cents,
    pub tip: Cents,
    pub external_ref_no: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateOrderRequest {
    pub client_order_id: String,
    pub session_id: String,
    pub actor_id: String,
    pub customer_id: Option<String>,
    pub service_type: String,
    pub table_number: Option<String>,
    pub discount: Cents,
    pub lines: Vec<CheckoutLineInput>,
    pub payments: Vec<CheckoutPaymentInput>,
    pub paid_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderEditRequest {
    pub idempotency_key: String,
    pub order_id: String,
    pub item_id: String,
    pub actor_id: String,
    pub surcharge: Cents,
    pub updated_modifiers_json: String,
    pub payment_method: String,
    pub edited_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefundOrderRequest {
    pub idempotency_key: String,
    pub order_id: String,
    pub actor_id: String,
    pub refund_amount: Cents,
    pub reason: String,
    pub refunded_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderSnapshot {
    pub order: orders::Model,
    pub items: Vec<order_items::Model>,
    pub payments: Vec<order_payments::Model>,
}
