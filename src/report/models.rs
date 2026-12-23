use crate::shared::Cents;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HourlySalesBucket {
    pub local_hour: u32,
    pub order_count: i64,
    pub net_sales: Cents,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MenuQuadrant {
    Star,
    Plowhorse,
    Puzzle,
    Dog,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuEngineeringItem {
    pub product_id: String,
    pub product_name: String,
    pub units_sold: i64,
    pub total_net_revenue: Cents,
    pub total_cogs: Cents,
    pub total_margin: Cents,
    pub unit_margin: Cents,
    pub quadrant: MenuQuadrant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZReportSummary {
    pub business_date: String,
    pub valid_order_count: i64,
    pub gross_sales: Cents,
    pub discount_total: Cents,
    pub adjustment_total: Cents,
    pub refunded_total: Cents,
    pub net_sales: Cents,
    pub tax_collected: Cents,
    pub tips_collected: Cents,
    pub tender_breakdown: BTreeMap<String, Cents>,
    pub expected_drawer_cash: Cents,
    pub counted_drawer_cash: Cents,
    pub cash_variance: Cents,
}
