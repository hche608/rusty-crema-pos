//! Reporting & Analytics domain: SQL-aggregated Z-Reports, timezone-aware hourly buckets,
//! and Menu Engineering 4-quadrant matrix.

pub mod error;
pub mod menu_matrix;
pub mod models;
pub mod service;

pub use error::ReportError;
pub use menu_matrix::build_menu_engineering_matrix;
pub use models::{
    HourlyBucketDto, HourlySalesResponse, MenuEngineeringItem, MenuEngineeringResponse,
    MenuQuadrant, ZReportVerification,
};
pub use service::{build_hourly_sales_buckets, build_z_report_verification};
