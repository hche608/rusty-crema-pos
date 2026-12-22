use sea_orm::DbErr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum OrderError {
    #[error("Parked cart {0} not found or already closed")]
    ParkedCartNotFound(String),
    #[error("Optimistic lock conflict on parked cart {0} (stale version)")]
    ParkedCartVersionConflict(String),
    #[error("POS session {0} not found or not OPEN")]
    SessionNotOpen(String),
    #[error("Order {0} not found")]
    OrderNotFound(String),
    #[error("Order item {0} not found on order")]
    OrderItemNotFound(String),
    #[error("OrderEdit rejected: item {0} is already prepared or completed")]
    OrderEditAfterPreparation(String),
    #[error("OrderEdit surcharge cannot be negative (use partial refund for quantity reductions)")]
    NegativeOrderEditDelta,
    #[error("Payment total ({paid}) does not match order net ({net}) + tips ({tips})")]
    PaymentMismatch { paid: i64, net: i64, tips: i64 },
    #[error("Refund amount ({requested}) exceeds refundable net balance ({available})")]
    RefundExceedsBalance { requested: i64, available: i64 },
    #[error("Invalid order input: {0}")]
    Validation(String),
    #[error("Database error: {0}")]
    Database(#[from] DbErr),
}
