use super::error::HardwareError;
use crate::shared::Cents;
use async_trait::async_trait;

/// Peripheral abstraction for ESC/POS receipt & kitchen/bar ticket printers.
/// Only hardware peripherals use fault-injectable implementations in tests.
#[async_trait]
pub trait Printer: Send + Sync {
    async fn print_ticket(&self, station: &str, payload: &str) -> Result<(), HardwareError>;
}

/// Peripheral abstraction for RJ11/RJ12 cash drawer kick solenoids.
#[async_trait]
pub trait CashDrawer: Send + Sync {
    async fn kick_open(&self, reason: &str) -> Result<(), HardwareError>;
}

/// Peripheral abstraction for integrated EFTPOS / card payment terminals.
#[async_trait]
pub trait PaymentTerminal: Send + Sync {
    async fn charge(&self, amount: Cents, reference: &str) -> Result<String, HardwareError>;
}
