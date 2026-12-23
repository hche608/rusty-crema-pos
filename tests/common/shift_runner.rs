use super::blueprint::StoreBlueprint;
use super::harness::PosTestApp;
use super::shadow_ledger::ShadowLedger;
use chrono::{DateTime, Duration, Utc};
use crema_pos::order::{
    create_order, edit_order_before_completion, refund_order, CheckoutLineInput,
    CheckoutPaymentInput, CreateOrderRequest, OrderEditRequest, RefundLineInput,
    RefundOrderRequest,
};
use crema_pos::session::{
    close_session, open_session, record_drawer_movement, CloseSessionRequest,
    DrawerMovementType, OpenSessionRequest,
};
use crema_pos::shared::{compute_cumulative_refund, Cents, TaxBps};
use rand::rngs::StdRng;
use rand::Rng;

const OPENING_FLOAT_CENTS: i64 = 30_000;

struct ShiftSimState<'a> {
    app: &'a PosTestApp,
    bp: &'a StoreBlueprint,
    ledger: &'a mut ShadowLedger,
    rng: &'a mut StdRng,
    session_id: String,
    business_date: String,
    open_ts: DateTime<Utc>,
    expected_cash: i64,
}

/// Simulates one full business day shift: open -> orders -> edits -> refunds -> close.
pub async fn run_single_shift(
    app: &PosTestApp,
    bp: &StoreBlueprint,
    ledger: &mut ShadowLedger,
    rng: &mut StdRng,
    day_index: i64,
) {
    let open_ts = bp.base_utc + Duration::days(day_index);
    let session = open_session(
        &app.db,
        OpenSessionRequest {
            terminal_id: bp.terminal_id.clone(),
            cashier_id: bp.cashier_id.clone(),
            opening_cash_cents: Cents::new(OPENING_FLOAT_CENTS),
            checklist_snapshot_json: r#"{"grinder_ok":true}"#.to_string(),
            opened_at: open_ts,
        },
    )
    .await
    .unwrap_or_else(|e| panic!("day {day_index} open_session failed: {e}"));

    let mut ctx = ShiftSimState {
        app,
        bp,
        ledger,
        rng,
        session_id: session.id.clone(),
        business_date: session.business_date,
        open_ts,
        expected_cash: OPENING_FLOAT_CENTS,
    };
    ctx.run_orders_and_drawer(day_index).await;
    ctx.finish_shift(day_index).await;
}

impl ShiftSimState<'_> {
    async fn run_orders_and_drawer(&mut self, day_index: i64) {
        let order_count = self.rng.random_range(4_usize..=7);
        for ord_idx in 0..order_count {
            self.simulate_single_order(day_index, ord_idx).await;
        }
        let pay_out_ts = self.open_ts + Duration::hours(5);
        record_drawer_movement(
            &self.app.db,
            &self.session_id,
            &self.bp.cashier_id,
            DrawerMovementType::PayOut,
            Cents::new(1_500),
            "Emergency milk purchase",
            pay_out_ts,
        )
        .await
        .unwrap_or_else(|e| panic!("pay_out failed: {e}"));
        self.expected_cash -= 1_500;
    }

    async fn finish_shift(&mut self, day_index: i64) {
        let close_ts = self.open_ts + Duration::hours(8);
        let summary = close_session(
            &self.app.db,
            CloseSessionRequest {
                session_id: self.session_id.clone(),
                actor_id: self.bp.cashier_id.clone(),
                approver_id: None,
                counted_cash_cents: Cents::new(self.expected_cash),
                closed_at: close_ts,
            },
        )
        .await
        .unwrap_or_else(|e| panic!("day {day_index} close_session failed: {e}"));
        assert_eq!(summary.cash_variance, Cents::ZERO);
    }

    async fn simulate_single_order(&mut self, day_index: i64, ord_idx: usize) {
        let order_ts = self.open_ts + Duration::minutes((ord_idx as i64 + 1) * 20);
        let client_id = format!("sim-d{day_index:02}-o{ord_idx:02}");
        let use_cash = self.rng.random_bool(0.35);
        let qty = self.rng.random_range(1_i64..=3);
        let item_idx = self.rng.random_range(0..self.bp.products.len());
        let (prod_id, prod_name, unit_price, est_cost) = &self.bp.products[item_idx];
        let gross = unit_price * qty;
        let tip = if !use_cash && self.rng.random_bool(0.25) { 200 } else { 0 };
        let method = if use_cash { "CASH" } else { "EFTPOS" };

        let snap = create_order(
            &self.app.db,
            CreateOrderRequest {
                client_order_id: client_id.clone(),
                session_id: self.session_id.clone(),
                actor_id: self.bp.cashier_id.clone(),
                customer_id: None,
                service_type: "TAKEAWAY".to_string(),
                table_number: None,
                discount: Cents::ZERO,
                lines: vec![CheckoutLineInput {
                    product_id: prod_id.clone(),
                    product_name: prod_name.clone(),
                    prep_station: "BAR".to_string(),
                    dining_option: "TAKEAWAY".to_string(),
                    unit_price: Cents::new(*unit_price),
                    estimated_cost: Cents::new(*est_cost),
                    tax_rate: TaxBps::new(1500),
                    quantity: qty,
                    modifiers_json: "[]".to_string(),
                    signature: format!("{prod_name}:std"),
                }],
                payments: vec![CheckoutPaymentInput {
                    method: method.to_string(),
                    amount: Cents::new(gross),
                    tip: Cents::new(tip),
                    external_ref_no: None,
                }],
                paid_at: order_ts,
            },
        )
        .await
        .unwrap_or_else(|e| panic!("create_order {client_id} failed: {e}"));

        if use_cash {
            self.expected_cash += gross;
        }
        self.ledger.record_sale(&self.business_date, gross, 0, tip);
        self.maybe_edit_or_refund(&snap, &client_id, method, order_ts).await;
    }

    async fn maybe_edit_or_refund(
        &mut self,
        snap: &crema_pos::order::OrderSnapshot,
        client_id: &str,
        method: &str,
        order_ts: DateTime<Utc>,
    ) {
        let first_item = &snap.items[0];
        if first_item.quantity == 1 && self.rng.random_bool(0.15) {
            let delta = first_item.unit_price_snapshot_cents;
            let edit_ts = order_ts + Duration::minutes(2);
            edit_order_before_completion(
                &self.app.db,
                OrderEditRequest {
                    order_id: snap.order.id.clone(),
                    item_id: first_item.id.clone(),
                    new_quantity: 2,
                    additional_payment: CheckoutPaymentInput {
                        method: "EFTPOS".to_string(),
                        amount: Cents::new(delta),
                        tip: Cents::ZERO,
                        external_ref_no: None,
                    },
                    actor_id: self.bp.cashier_id.clone(),
                    idempotency_key: format!("edit-{client_id}"),
                    edited_at: edit_ts,
                },
            )
            .await
            .unwrap_or_else(|e| panic!("edit_order {client_id} failed: {e}"));
            self.ledger.record_sale(&self.business_date, delta, 0, 0);
        } else if first_item.quantity >= 2 && self.rng.random_bool(0.20) {
            let refund_ts = order_ts + Duration::minutes(5);
            let ref_cents = compute_cumulative_refund(
                Cents::new(first_item.net_line_amount_cents),
                first_item.quantity,
                1,
                Cents::ZERO,
            )
            .as_i64();
            refund_order(
                &self.app.db,
                RefundOrderRequest {
                    order_id: snap.order.id.clone(),
                    lines: vec![RefundLineInput { item_id: first_item.id.clone(), refund_qty: 1 }],
                    actor_id: self.bp.cashier_id.clone(),
                    idempotency_key: format!("ref-{client_id}"),
                    reason: "Customer changed mind".to_string(),
                    refunded_at: refund_ts,
                },
            )
            .await
            .unwrap_or_else(|e| panic!("refund_order {client_id} failed: {e}"));
            if method == "CASH" {
                self.expected_cash -= ref_cents;
            }
            self.ledger.record_refund(&self.business_date, ref_cents);
        }
    }
}
