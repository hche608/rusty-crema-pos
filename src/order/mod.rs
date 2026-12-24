//! Order & Checkout domain: atomic POS checkout, idempotent replay, parked carts,
//! and cumulative-remainder refund engine.

pub mod checkout;
pub mod error;
pub mod ledger;
pub mod models;
pub mod parked;
pub mod refund;
pub mod repository;

pub use checkout::{compute_line_effective_unit_price, create_order, edit_order_item};
pub use error::OrderError;
pub use ledger::{next_order_number, prune_synced_outbox_events};
pub use models::{
    CheckoutLine, CreateOrderRequest, OrderEditRequest, OrderItemDto, OrderPaymentDto,
    OrderSnapshot, RefundLineRequest, RefundOrderRequest, UpsertParkedCartRequest,
};
pub use parked::upsert_parked_cart;
pub use refund::refund_order;
pub use repository::load_order_snapshot;
