use sea_orm::DbErr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HardwareError {
    #[error("Thermal printer device offline or out of paper: {0}")]
    PrinterOffline(String),
    #[error("Cash drawer failed to open on port: {0}")]
    DrawerFault(String),
    #[error("EFTPOS terminal declined or timed out: {0}")]
    TerminalFault(String),
    #[error("Order {0} not found for ticket rendering")]
    OrderNotFound(String),
    #[error("Database error: {0}")]
    Database(#[from] DbErr),
}
