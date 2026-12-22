//! Catalog domain: products, modifier groups, combos, barcode rules,
//! modifier dead-end prevention, sold-out flags, and atomic daily batch stock.

pub mod error;
pub mod models;
pub mod service;
pub mod validator;

pub use error::CatalogError;
pub use models::{
    BarcodeScanResult, CatalogItemView, ModifierOptionView, StockDeductionResult,
    UpsertProductRequest,
};
pub use service::{
    attach_modifier_group, consume_daily_stock_atomic, resolve_barcode_scan, set_product_sold_out,
    upsert_product,
};
pub use validator::validate_modifier_group_selection;
