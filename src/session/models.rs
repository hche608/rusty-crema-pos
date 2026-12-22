use crate::{entities::pos_sessions, shared::Cents};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenSessionRequest {
    pub terminal_id: String,
    pub cashier_id: String,
    pub opening_cash_cents: Cents,
    pub checklist_snapshot_json: String,
    pub opened_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloseSessionRequest {
    pub session_id: String,
    pub actor_id: String,
    pub approver_id: Option<String>,
    pub counted_cash_cents: Cents,
    pub closed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloseSessionSummary {
    pub session: pos_sessions::Model,
    pub abandoned_carts_cleaned: u64,
    pub auto_closed_time_entries: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DrawerMovementType {
    CashIn,
    PettyExpense,
}

impl DrawerMovementType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CashIn => "CASH_IN",
            Self::PettyExpense => "PETTY_EXPENSE",
        }
    }
}
