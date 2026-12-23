use sea_orm::DbErr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum OperationsError {
    #[error("Staff member '{0}' not found or archived")]
    StaffNotFound(String),
    #[error("Invalid staff PIN credentials")]
    InvalidPin,
    #[error("Staff member '{0}' already has an active open timeclock shift")]
    AlreadyClockedIn(String),
    #[error("No open timeclock shift found for staff member '{0}'")]
    NotClockedIn(String),
    #[error("Inventory item '{0}' not found")]
    InventoryItemNotFound(String),
    #[error("Insufficient inventory stock for item '{item_id}' (requested {requested})")]
    InsufficientInventoryStock { item_id: String, requested: i64 },
    #[error("Invalid operations input: {0}")]
    Validation(String),
    #[error("Database error: {0}")]
    Database(#[from] DbErr),
}
