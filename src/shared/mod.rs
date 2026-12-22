//! Shared domain primitives: integer money (`Cents`), basis-point tax rates (`TaxBps`),
//! timezone-aware business-date cutoff calculation, SHA-256 hash chaining, and proportional allocators.

pub mod allocator;
pub mod crypto;
pub mod money;
pub mod time;

pub use allocator::{
    allocate_by_weight, allocate_combo_children, compute_cumulative_refund,
};
pub use crypto::compute_event_hash;
pub use money::{Cents, TaxBps};
pub use time::resolve_business_date;
