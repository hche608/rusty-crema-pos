//! Independent in-memory shadow ledger used to cross-check 30-day lifecycle reports to the exact cent.

use std::collections::HashMap;

#[derive(Debug, Default)]
pub struct ShadowLedger {
    pub gross_sales_cents: i64,
    pub discount_cents: i64,
    pub adjustment_cents: i64,
    pub refunded_cents: i64,
    pub tax_cents: i64,
    pub tip_cents: i64,
    pub gift_card_liability_cents: i64,
    pub valid_order_count: i64,
    pub valid_cup_count: i64,
    pub payment_totals_by_method: HashMap<String, i64>,
}

impl ShadowLedger {
    pub fn expected_net_sales_cents(&self) -> i64 {
        self.gross_sales_cents - self.discount_cents + self.adjustment_cents - self.refunded_cents
    }
}
