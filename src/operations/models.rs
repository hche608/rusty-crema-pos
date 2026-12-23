use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyPinRequest {
    pub staff_id: String,
    pub pin_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthenticatedStaff {
    pub staff_id: String,
    pub name: String,
    pub role: String,
    pub hourly_rate_cents: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClockInRequest {
    pub staff_id: String,
    pub business_date: String,
    pub clock_in_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClockOutRequest {
    pub staff_id: String,
    pub break_minutes: i64,
    pub clock_out_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordWasteRequest {
    pub session_id: Option<String>,
    pub actor_id: String,
    pub approver_id: Option<String>,
    pub inventory_item_id: Option<String>,
    pub product_id: Option<String>,
    pub quantity: i64,
    pub unit_cost_cents: i64,
    pub reason: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryDeductionItem {
    pub inventory_item_id: String,
    pub deducted_qty: i64,
    pub remaining_qty: i64,
}
