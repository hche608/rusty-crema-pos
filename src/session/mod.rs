//! POS shift sessions, session-anchored business_date locking, pre-close guards,
//! drawer movements, and append-only audit logs.

pub mod error;
pub mod guards;
pub mod models;
pub mod service;

pub use error::SessionError;
pub use models::{
    CloseSessionRequest, CloseSessionSummary, DrawerMovementType, OpenSessionRequest,
};
pub use service::{close_session, open_session, record_drawer_movement};
