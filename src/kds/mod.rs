//! Kitchen Display System (KDS) domain: multi-station queues (`BAR` / `CABINET` / `KITCHEN`),
//! item-level `prepared_quantity` bump verification, course Hold/Fire pacing, and Expo completion.

pub mod error;
pub mod models;
pub mod service;

pub use error::KdsError;
pub use models::{BumpItemResult, FireCourseResult, StationQueueItem, StationTicketGroup};
pub use service::{bump_order_item, fire_order_course, hold_order_course, list_station_queue};
