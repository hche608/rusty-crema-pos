//! Independent in-memory shadow ledger used to cross-check 30-day lifecycle reports to the exact cent.

use std::collections::HashMap;

#[derive(Debug, Default, Clone)]
pub struct DailyShadowSnapshot {
    pub business_date: String,
    pub gross_sales_cents: i64,
    pub discount_cents: i64,
    pub adjustment_cents: i64,
    pub refunded_cents: i64,
    pub net_sales_cents: i64,
    pub tax_cents: i64,
    pub tip_cents: i64,
    pub expected_cash_drawer_cents: i64,
    pub valid_order_count: i64,
    pub valid_cup_count: i64,
}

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
    pub daily_snapshots: HashMap<String, DailyShadowSnapshot>,
    pub session_event_hashes: HashMap<String, Vec<String>>,
}

impl ShadowLedger {
    pub fn expected_net_sales_cents(&self) -> i64 {
        self.gross_sales_cents - self.discount_cents + self.adjustment_cents - self.refunded_cents
    }

    pub fn record_order_sale(
        &mut self,
        business_date: &str,
        gross_cents: i64,
        discount_cents: i64,
        tax_cents: i64,
        tip_cents: i64,
        cup_count: i64,
        payments: &[(&str, i64)],
    ) {
        let net_cents = gross_cents - discount_cents;
        self.gross_sales_cents += gross_cents;
        self.discount_cents += discount_cents;
        self.tax_cents += tax_cents;
        self.tip_cents += tip_cents;
        self.valid_order_count += 1;
        self.valid_cup_count += cup_count;

        let mut cash_in_cents = 0;
        for (method, amount) in payments {
            *self
                .payment_totals_by_method
                .entry((*method).to_string())
                .or_insert(0) += *amount;
            if *method == "GIFT_CARD" {
                self.gift_card_liability_cents -= *amount;
            }
            if *method == "CASH" {
                cash_in_cents += *amount;
            }
        }

        let snap = self
            .daily_snapshots
            .entry(business_date.to_string())
            .or_insert_with(|| DailyShadowSnapshot {
                business_date: business_date.to_string(),
                ..Default::default()
            });
        snap.gross_sales_cents += gross_cents;
        snap.discount_cents += discount_cents;
        snap.net_sales_cents += net_cents;
        snap.tax_cents += tax_cents;
        snap.tip_cents += tip_cents;
        snap.expected_cash_drawer_cents += cash_in_cents;
        snap.valid_order_count += 1;
        snap.valid_cup_count += cup_count;
    }

    pub fn record_order_edit(
        &mut self,
        business_date: &str,
        adjustment_delta_cents: i64,
        tax_delta_cents: i64,
        payment_method: &str,
        collected_cents: i64,
    ) {
        self.adjustment_cents += adjustment_delta_cents;
        self.tax_cents += tax_delta_cents;
        *self
            .payment_totals_by_method
            .entry(payment_method.to_string())
            .or_insert(0) += collected_cents;
        if payment_method == "GIFT_CARD" {
            self.gift_card_liability_cents -= collected_cents;
        }

        let snap = self
            .daily_snapshots
            .entry(business_date.to_string())
            .or_insert_with(|| DailyShadowSnapshot {
                business_date: business_date.to_string(),
                ..Default::default()
            });
        snap.adjustment_cents += adjustment_delta_cents;
        snap.net_sales_cents += adjustment_delta_cents;
        snap.tax_cents += tax_delta_cents;
        if payment_method == "CASH" {
            snap.expected_cash_drawer_cents += collected_cents;
        }
    }

    pub fn record_refund(
        &mut self,
        business_date: &str,
        refunded_cents: i64,
        tax_refunded_cents: i64,
        cup_delta: i64,
        refund_method: &str,
    ) {
        self.refunded_cents += refunded_cents;
        self.tax_cents -= tax_refunded_cents;
        self.valid_cup_count -= cup_delta;
        *self
            .payment_totals_by_method
            .entry(refund_method.to_string())
            .or_insert(0) -= refunded_cents;
        if refund_method == "GIFT_CARD" {
            self.gift_card_liability_cents += refunded_cents;
        }

        let snap = self
            .daily_snapshots
            .entry(business_date.to_string())
            .or_insert_with(|| DailyShadowSnapshot {
                business_date: business_date.to_string(),
                ..Default::default()
            });
        snap.refunded_cents += refunded_cents;
        snap.net_sales_cents -= refunded_cents;
        snap.tax_cents -= tax_refunded_cents;
        snap.valid_cup_count -= cup_delta;
        if refund_method == "CASH" {
            snap.expected_cash_drawer_cents -= refunded_cents;
        }
    }

    pub fn record_gift_card_issue(&mut self, amount_cents: i64, payment_method: &str) {
        self.gift_card_liability_cents += amount_cents;
        *self
            .payment_totals_by_method
            .entry(payment_method.to_string())
            .or_insert(0) += amount_cents;
    }

    pub fn record_session_event_hash(&mut self, session_id: &str, event_hash: String) {
        self.session_event_hashes
            .entry(session_id.to_string())
            .or_default()
            .push(event_hash);
    }
}
