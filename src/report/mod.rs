//! Financial reporting & analytics domain: in-memory hourly bucket aggregation,
//! Menu Engineering 4-quadrant matrix (Star/Plowhorse/Puzzle/Dog), and Z-Report verification.

pub mod error;
pub mod models;
pub mod service;

pub use error::ReportError;
pub use models::{
    HourlySalesBucket, MenuEngineeringItem, MenuQuadrant, ZReportSummary,
};
pub use service::{
    build_hourly_sales_buckets, build_menu_engineering_matrix, generate_z_report,
};
