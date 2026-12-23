use crate::hardware::{HardwareError, Printer};
use async_trait::async_trait;
use sea_orm::DatabaseConnection;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub db: DatabaseConnection,
    pub printer: Arc<dyn Printer>,
}

impl AppState {
    pub fn new(db: DatabaseConnection, printer: Arc<dyn Printer>) -> Self {
        Self { db, printer }
    }

    pub fn with_db(db: DatabaseConnection) -> Self {
        Self {
            db,
            printer: Arc::new(NoopPrinter),
        }
    }
}

/// Default no-op thermal printer adapter used when no physical device is attached.
#[derive(Debug, Default)]
pub struct NoopPrinter;

#[async_trait]
impl Printer for NoopPrinter {
    async fn print_ticket(&self, _station: &str, _payload: &str) -> Result<(), HardwareError> {
        Ok(())
    }
}
