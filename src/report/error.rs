use sea_orm::DbErr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ReportError {
    #[error("Invalid store timezone: {0}")]
    InvalidTimezone(String),
    #[error("Invalid UTC timestamp on order {order_id}: {raw}")]
    InvalidOrderTimestamp { order_id: String, raw: String },
    #[error("Z-Report ledger mismatch on {business_date}: net={net} != gross({gross}) - discount({discount}) + adjustment({adjustment}) - refunded({refunded})")]
    LedgerIdentityMismatch {
        business_date: String,
        net: i64,
        gross: i64,
        discount: i64,
        adjustment: i64,
        refunded: i64,
    },
    #[error("Database error: {0}")]
    Database(#[from] DbErr),
}
