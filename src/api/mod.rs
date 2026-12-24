//! Axum HTTP API layer: domain-isolated subrouters, shared application state,
//! and typed domain-to-HTTP error mapping.

pub mod auth;
pub mod catalog;
pub mod error;
pub mod hardware;
pub mod kds;
pub mod loyalty;
pub mod operations;
pub mod order;
pub mod report;
pub mod routes;
pub mod session;
pub mod state;

pub use auth::{ManagerAuth, StaffAuth};
pub use error::ApiError;
pub use routes::{router, router_with_state};
pub use state::AppState;
