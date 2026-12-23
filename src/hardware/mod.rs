//! Hardware abstraction layer: thermal printers, cash drawers, payment terminals,
//! ESC/POS ticket rendering (SINGLE_STATION partition merge, HELD course isolation,
//! printed_quantity delta deduplication), and print_jobs retry worker.

pub mod error;
pub mod escpos;
pub mod traits;
pub mod worker;

pub use error::HardwareError;
pub use escpos::{render_prep_tickets, DeploymentMode, PrepTicketPlan, TicketLine};
pub use traits::{CashDrawer, PaymentTerminal, Printer};
pub use worker::{dispatch_incremental_prep_tickets, retry_pending_print_jobs, RetryWorkerStats};
