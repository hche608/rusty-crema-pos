use sea_orm::DbErr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("Store settings have not been initialized")]
    StoreNotConfigured,
    #[error("Terminal {0} already has an OPEN POS session")]
    SessionAlreadyOpen(String),
    #[error("POS session {0} not found")]
    SessionNotFound(String),
    #[error("POS session {0} is already CLOSED")]
    SessionAlreadyClosed(String),
    #[error("Cannot close session {session_id}: {in_progress_count} order(s) still IN_PROGRESS")]
    InProgressOrdersBlockClose {
        session_id: String,
        in_progress_count: u64,
    },
    #[error("Invalid business date configuration: {0}")]
    InvalidBusinessDate(String),
    #[error("Invalid drawer movement amount: must be strictly positive")]
    InvalidDrawerAmount,
    #[error("Database error: {0}")]
    Database(#[from] DbErr),
}
