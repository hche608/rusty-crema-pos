//! Store operations domain: staff PIN authentication, shift timeclock (`clock_in` / `clock_out`),
//! recipe-driven inventory consumption deduction, and waste/spoilage logging.

pub mod error;
pub mod models;
pub mod service;

pub use error::OperationsError;
pub use models::{
    AuthenticatedStaff, ClockInRequest, ClockOutRequest, InventoryDeductionItem,
    RecordWasteRequest, VerifyPinRequest,
};
pub use service::{
    clock_in_staff, clock_out_staff, deduct_recipe_inventory, record_waste_log, verify_staff_pin,
};
