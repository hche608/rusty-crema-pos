use sea_orm::DbErr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("Product {0} not found or archived")]
    ProductNotFound(String),
    #[error("Modifier group {0} not found or archived")]
    ModifierGroupNotFound(String),
    #[error("Modifier group '{group_name}' requires at least {min_select} available option(s), but only {available} active option(s) remain")]
    ModifierDeadEnd {
        group_name: String,
        min_select: i64,
        available: i64,
    },
    #[error("Invalid modifier group bounds: min_select ({min_select}) > max_select ({max_select})")]
    InvalidGroupBounds { min_select: i64, max_select: i64 },
    #[error("Product {product_id} is sold out or lacks sufficient daily stock (requested {requested})")]
    InsufficientDailyStock { product_id: String, requested: i64 },
    #[error("Barcode '{0}' matched no product or active rule")]
    BarcodeNotFound(String),
    #[error("Database error: {0}")]
    Database(#[from] DbErr),
}
