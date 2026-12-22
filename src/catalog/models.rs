use crate::shared::{Cents, TaxBps};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpsertProductRequest {
    pub id: Option<String>,
    pub name: String,
    pub product_type: String,
    pub base_price: Cents,
    pub estimated_cost: Cents,
    pub tax_rate: TaxBps,
    pub prep_station: String,
    pub daily_stock_remaining: Option<i64>,
    pub barcode: Option<String>,
    pub recipe_guide_markdown: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModifierOptionView {
    pub id: String,
    pub name: String,
    pub price_delta: Cents,
    pub override_prep_station: Option<String>,
    pub is_sold_out: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogItemView {
    pub id: String,
    pub name: String,
    pub base_price: Cents,
    pub prep_station: String,
    pub daily_stock_remaining: Option<i64>,
    pub is_sold_out: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockDeductionResult {
    pub product_id: String,
    pub remaining_stock: Option<i64>,
    pub auto_marked_sold_out: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BarcodeScanResult {
    Product { product_id: String, name: String },
    ActionRule { action: String, raw_code: String },
}
