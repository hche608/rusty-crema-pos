use crate::{
    entities::{gift_card_transactions, gift_cards},
    shared::Cents,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IssueGiftCardRequest {
    pub card_no: String,
    pub initial_amount: Cents,
    pub expires_at: Option<DateTime<Utc>>,
    pub issued_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedeemGiftCardRequest {
    pub card_no: String,
    pub order_id: String,
    pub amount: Cents,
    pub redeemed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefundGiftCardRequest {
    pub card_no: String,
    pub order_id: String,
    pub amount: Cents,
    pub refunded_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GiftCardLedgerResult {
    pub card: gift_cards::Model,
    pub transaction: gift_card_transactions::Model,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StampAdjustmentRequest {
    pub customer_id: String,
    /// Positive delta accrues stamps on purchase; negative delta claws back stamps on refund/redemption.
    pub stamp_delta: i64,
    pub increment_orders: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomerStampStatus {
    pub customer_id: String,
    pub phone_or_code: String,
    pub stamp_balance: i64,
    pub total_orders: i64,
}
