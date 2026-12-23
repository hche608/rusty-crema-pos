use sea_orm::DbErr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum KdsError {
    #[error("Order {0} not found")]
    OrderNotFound(String),
    #[error("Order item {0} not found")]
    OrderItemNotFound(String),
    #[error("Order item {0} is still HELD and cannot be bumped before Fire")]
    ItemStillHeld(String),
    #[error("Invalid bump quantity ({requested}) for item {item_id} (remaining: {remaining})")]
    InvalidBumpQuantity {
        item_id: String,
        requested: i64,
        remaining: i64,
    },
    #[error("Database error: {0}")]
    Database(#[from] DbErr),
}
