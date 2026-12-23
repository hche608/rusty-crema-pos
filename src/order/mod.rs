//! Order domain: optimistic parked carts, idempotent checkout,
//! pre-completion order edits, and original-path cumulative refunds.

pub mod checkout;
pub mod error;
pub mod ledger;
pub mod models;
pub mod refund;
pub mod repository;

pub use checkout::{create_order, edit_order_before_completion, upsert_parked_cart};
pub use error::OrderError;
pub use models::{
    CheckoutLineInput, CheckoutPaymentInput, CreateOrderRequest, OrderEditRequest, OrderSnapshot,
    ParkCartRequest, RefundLineInput, RefundOrderRequest,
};
pub use refund::refund_order;
