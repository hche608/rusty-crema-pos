use sea_orm::DbErr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LoyaltyError {
    #[error("Gift card '{0}' not found")]
    GiftCardNotFound(String),
    #[error("Gift card '{0}' already exists")]
    GiftCardAlreadyExists(String),
    #[error("Gift card '{0}' is not ACTIVE (status: {1})")]
    GiftCardInactive(String, String),
    #[error("Insufficient balance on gift card '{card_no}' (requested {requested} cents)")]
    InsufficientGiftCardBalance { card_no: String, requested: i64 },
    #[error("Customer '{0}' not found")]
    CustomerNotFound(String),
    #[error("Insufficient stamp balance on customer '{customer_id}' (requested {requested})")]
    InsufficientStamps { customer_id: String, requested: i64 },
    #[error("Invalid loyalty amount or quantity: {0}")]
    Validation(String),
    #[error("Database error: {0}")]
    Database(#[from] DbErr),
}
