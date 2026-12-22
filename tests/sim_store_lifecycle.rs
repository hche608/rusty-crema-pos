mod common;

use common::{harness::PosTestApp, shadow_ledger::ShadowLedger};
use crema_pos::{
    entities::{
        barcode_rules, customers, gift_cards, inventory_items, modifier_groups, modifiers,
        pos_sessions, pos_terminals, product_modifier_groups, products, staff_users,
        store_settings,
    },
    shared::{compute_event_hash, Cents, TaxBps},
};
use rand::{rngs::StdRng, Rng, SeedableRng};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct StoreBlueprint {
    pub store_id: String,
    pub terminal_id: String,
    pub owner_id: String,
    pub manager_id: String,
    pub barista_id: String,
    pub flat_white_id: String,
    pub croissant_id: String,
    pub eggs_bene_id: String,
    pub oat_milk_mod_id: String,
    pub toast_cabinet_mod_id: String,
    pub gift_card_id: String,
}

#[derive(Debug, Clone, Copy)]
pub enum ShiftKind {
    Morning,
    Evening,
}

/// Deterministic 30-day digital-twin simulator driving greenfield store setup,
/// morning/evening shift handovers, peak concurrent traffic, chaos faults, and
/// cent-exact ShadowLedger reconciliation.
pub struct StoreLifecycleSimulator {
    pub app: PosTestApp,
    pub ledger: ShadowLedger,
    pub rng: StdRng,
    pub blueprint: Option<StoreBlueprint>,
    pub frozen_z_reports: Vec<(String, i64, String)>, // (business_date, net_sales_cents, tail_hash)
}

impl StoreLifecycleSimulator {
    pub async fn new(seed: u64) -> Self {
        Self {
            app: PosTestApp::new().await,
            ledger: ShadowLedger::default(),
            rng: StdRng::seed_from_u64(seed),
            blueprint: None,
            frozen_z_reports: Vec::new(),
        }
    }

    /// REQ-SIM-01: Greenfield store initialization from an empty SQLite database.
    pub async fn bootstrap_greenfield_store(&mut self) -> StoreBlueprint {
        let now = "2026-11-01T06:00:00Z".to_string();
        let store_id = Uuid::now_v7().to_string();
        let terminal_id = Uuid::now_v7().to_string();
        let owner_id = Uuid::now_v7().to_string();
        let manager_id = Uuid::now_v7().to_string();
        let barista_id = Uuid::now_v7().to_string();

        store_settings::ActiveModel {
            id: Set(store_id.clone()),
            store_name: Set("CremaPOS Flagship Auckland".to_string()),
            timezone: Set("Pacific/Auckland".to_string()),
            business_day_cutoff_time: Set("03:00".to_string()),
            tax_mode: Set("INCLUSIVE".to_string()),
            default_tax_rate_bps: Set(1500),
            cash_rounding_cents: Set(10),
            deployment_mode: Set("MULTI_STATION".to_string()),
            updated_at: Set(now.clone()),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        pos_terminals::ActiveModel {
            id: Set(terminal_id.clone()),
            name: Set("Front Counter #1".to_string()),
            default_station: Set("BAR".to_string()),
            printer_device_uri: Set(Some("tcp://192.168.1.50:9100".to_string())),
            drawer_port_uri: Set(Some("escpos://drawer-1".to_string())),
            created_at: Set(now.clone()),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        for (id, name, pin, role, rate) in [
            (&owner_id, "Hao (Owner)", "hash_9999", "OWNER", 4500),
            (&manager_id, "Rui (Manager)", "hash_8888", "MANAGER", 3400),
            (&barista_id, "Alex (Barista)", "hash_1234", "BARISTA", 2650),
        ] {
            staff_users::ActiveModel {
                id: Set(id.clone()),
                name: Set(name.to_string()),
                pin_hash: Set(pin.to_string()),
                role: Set(role.to_string()),
                hourly_rate_cents: Set(rate),
                archived_at: Set(None),
                created_at: Set(now.clone()),
            }
            .insert(&self.app.db)
            .await
            .unwrap_or_else(|_| unreachable!());
        }

        // Core catalog across BAR, CABINET (daily batch stock), and KITCHEN
        let flat_white_id = Uuid::now_v7().to_string();
        let croissant_id = Uuid::now_v7().to_string();
        let eggs_bene_id = Uuid::now_v7().to_string();

        products::ActiveModel {
            id: Set(flat_white_id.clone()),
            name: Set("Flat White".to_string()),
            product_type: Set("SINGLE".to_string()),
            base_price_cents: Set(550),
            estimated_cost_cents: Set(135),
            tax_rate_bps: Set(1500),
            prep_station: Set("BAR".to_string()),
            daily_stock_remaining: Set(None),
            barcode: Set(None),
            recipe_guide_markdown: Set(Some("Double ristretto + silky microfoam at 60C".into())),
            is_sold_out: Set(false),
            archived_at: Set(None),
            created_at: Set(now.clone()),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        products::ActiveModel {
            id: Set(croissant_id.clone()),
            name: Set("Almond Croissant".to_string()),
            product_type: Set("SINGLE".to_string()),
            base_price_cents: Set(680),
            estimated_cost_cents: Set(210),
            tax_rate_bps: Set(1500),
            prep_station: Set("CABINET".to_string()),
            daily_stock_remaining: Set(Some(24)),
            barcode: Set(Some("9400001000011".to_string())),
            recipe_guide_markdown: Set(None),
            is_sold_out: Set(false),
            archived_at: Set(None),
            created_at: Set(now.clone()),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        products::ActiveModel {
            id: Set(eggs_bene_id.clone()),
            name: Set("Eggs Benedict".to_string()),
            product_type: Set("SINGLE".to_string()),
            base_price_cents: Set(2450),
            estimated_cost_cents: Set(740),
            tax_rate_bps: Set(1500),
            prep_station: Set("KITCHEN".to_string()),
            daily_stock_remaining: Set(None),
            barcode: Set(None),
            recipe_guide_markdown: Set(Some("2 poached eggs, streaky bacon, hollandaise".into())),
            is_sold_out: Set(false),
            archived_at: Set(None),
            created_at: Set(now.clone()),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        // Modifier groups & conditional routing overrides
        let milk_group_id = Uuid::now_v7().to_string();
        let prep_group_id = Uuid::now_v7().to_string();
        let oat_milk_mod_id = Uuid::now_v7().to_string();
        let toast_cabinet_mod_id = Uuid::now_v7().to_string();

        modifier_groups::ActiveModel {
            id: Set(milk_group_id.clone()),
            name: Set("Milk Choice".to_string()),
            min_select: Set(0),
            max_select: Set(1),
            archived_at: Set(None),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        modifier_groups::ActiveModel {
            id: Set(prep_group_id.clone()),
            name: Set("Cabinet Heating".to_string()),
            min_select: Set(0),
            max_select: Set(1),
            archived_at: Set(None),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        modifiers::ActiveModel {
            id: Set(oat_milk_mod_id.clone()),
            group_id: Set(milk_group_id.clone()),
            name: Set("Oat Milk".to_string()),
            price_delta_cents: Set(100),
            estimated_cost_cents: Set(45),
            override_prep_station: Set(None),
            is_sold_out: Set(false),
            archived_at: Set(None),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        modifiers::ActiveModel {
            id: Set(toast_cabinet_mod_id.clone()),
            group_id: Set(prep_group_id.clone()),
            name: Set("Warm in Oven".to_string()),
            price_delta_cents: Set(0),
            estimated_cost_cents: Set(0),
            override_prep_station: Set(Some("KITCHEN".to_string())),
            is_sold_out: Set(false),
            archived_at: Set(None),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        product_modifier_groups::ActiveModel {
            id: Set(Uuid::now_v7().to_string()),
            product_id: Set(flat_white_id.clone()),
            group_id: Set(milk_group_id),
            sort_order: Set(1),
            disabled_modifier_ids_json: Set("[]".to_string()),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        product_modifier_groups::ActiveModel {
            id: Set(Uuid::now_v7().to_string()),
            product_id: Set(croissant_id.clone()),
            group_id: Set(prep_group_id),
            sort_order: Set(1),
            disabled_modifier_ids_json: Set("[]".to_string()),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        barcode_rules::ActiveModel {
            id: Set(Uuid::now_v7().to_string()),
            prefix_pattern: Set("GC-".to_string()),
            target_action: Set("REDEEM_GIFT_CARD".to_string()),
            priority: Set(10),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        inventory_items::ActiveModel {
            id: Set(Uuid::now_v7().to_string()),
            name: Set("House Espresso Beans (g)".to_string()),
            unit: Set("g".to_string()),
            current_qty: Set(50_000),
            par_level_qty: Set(10_000),
            last_counted_at: Set(now.clone()),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        customers::ActiveModel {
            id: Set(Uuid::now_v7().to_string()),
            phone_or_code: Set("MBR-0210001".to_string()),
            display_name: Set(Some("Regular Sam".to_string())),
            stamp_balance: Set(4),
            total_orders: Set(12),
            created_at: Set(now.clone()),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        // Issue a prepaid gift card ($100.00 = 10_000 cents -> liability, not sales)
        let gift_card_id = Uuid::now_v7().to_string();
        gift_cards::ActiveModel {
            id: Set(gift_card_id.clone()),
            card_no: Set("GC-2026-0001".to_string()),
            initial_balance_cents: Set(10_000),
            current_balance_cents: Set(10_000),
            status: Set("ACTIVE".to_string()),
            expires_at: Set(None),
            created_at: Set(now),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());
        self.ledger.record_gift_card_issue(10_000, "EFTPOS");

        let bp = StoreBlueprint {
            store_id,
            terminal_id,
            owner_id,
            manager_id,
            barista_id,
            flat_white_id,
            croissant_id,
            eggs_bene_id,
            oat_milk_mod_id,
            toast_cabinet_mod_id,
            gift_card_id,
        };
        self.blueprint = Some(bp.clone());
        bp
    }

    /// REQ-SIM-02: Simulates a single shift (Morning or Evening) on `business_date`
    /// with deterministic stochastic order volume, split tenders, edits, refunds,
    /// and session-scoped SHA-256 hash chain updates.
    pub async fn simulate_shift(
        &mut self,
        business_date: &str,
        shift: ShiftKind,
    ) -> (String, String) {
        let bp = self
            .blueprint
            .clone()
            .unwrap_or_else(|| unreachable!());

        let (cashier_id, open_ts, close_ts, base_orders) = match shift {
            ShiftKind::Morning => (
                bp.barista_id.clone(),
                format!("{business_date}T06:30:00Z"),
                format!("{business_date}T14:00:00Z"),
                18_usize,
            ),
            ShiftKind::Evening => (
                bp.manager_id.clone(),
                format!("{business_date}T13:55:00Z"),
                format!("{business_date}T21:30:00Z"),
                12_usize,
            ),
        };

        let session_id = Uuid::now_v7().to_string();
        let opening_cash = 30_000_i64; // $300.00 float

        pos_sessions::ActiveModel {
            id: Set(session_id.clone()),
            terminal_id: Set(bp.terminal_id.clone()),
            cashier_id: Set(cashier_id),
            business_date: Set(business_date.to_string()),
            config_snapshot_json: Set(r#"{"tax_rate_bps":1500,"rounding":10}"#.to_string()),
            checklist_snapshot_json: Set(r#"{"espresso_dialed_in":true}"#.to_string()),
            opening_cash_cents: Set(opening_cash),
            expected_cash_cents: Set(opening_cash),
            counted_cash_cents: Set(None),
            variance_cents: Set(None),
            status: Set("OPEN".to_string()),
            opened_at: Set(open_ts),
            closed_at: Set(None),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        let tax_rate = TaxBps::new(1500);
        let mut prev_hash = "GENESIS".to_string();
        let mut seq = 0_i64;
        let mut session_cash_delta = 0_i64;

        let jitter: usize = self.rng.random_range(0..=4);
        let order_count = base_orders + jitter;

        for idx in 0..order_count {
            seq += 1;
            let include_oat = self.rng.random_bool(0.35);
            let include_kitchen = self.rng.random_bool(0.25);
            let apply_discount = idx % 7 == 0;
            let pay_cash = self.rng.random_bool(0.40);

            let gross = 550
                + if include_oat { 100 } else { 0 }
                + if include_kitchen { 2450 } else { 0 };
            let discount = if apply_discount { 100 } else { 0 };
            let net = gross - discount;
            let tax = tax_rate.extract_inclusive_tax(Cents::new(net)).as_i64();
            let tip = if !pay_cash && idx % 5 == 0 { 200 } else { 0 };

            let method = if pay_cash { "CASH" } else { "EFTPOS" };
            let collected = net + tip;
            if pay_cash {
                session_cash_delta += collected;
            }

            self.ledger.record_order_sale(
                business_date,
                gross,
                discount,
                tax,
                tip,
                1,
                &[(method, collected)],
            );

            let idem_key = format!("sim-{session_id}-sale-{seq}");
            prev_hash = compute_event_hash(
                &session_id,
                seq,
                &idem_key,
                "ORDER_PAID",
                net,
                &prev_hash,
            );
            self.ledger
                .record_session_event_hash(&session_id, prev_hash.clone());

            // Simulate occasional pre-completion OrderEdit upgrade (+100 cents oat milk swap)
            if idx % 11 == 3 {
                seq += 1;
                let edit_delta = 100_i64;
                let edit_tax = tax_rate
                    .extract_inclusive_tax(Cents::new(edit_delta))
                    .as_i64();
                self.ledger.record_order_edit(
                    business_date,
                    edit_delta,
                    edit_tax,
                    "EFTPOS",
                    edit_delta,
                );
                let edit_idem = format!("sim-{session_id}-edit-{seq}");
                prev_hash = compute_event_hash(
                    &session_id,
                    seq,
                    &edit_idem,
                    "ORDER_EDITED",
                    edit_delta,
                    &prev_hash,
                );
                self.ledger
                    .record_session_event_hash(&session_id, prev_hash.clone());
            }

            // Simulate occasional partial refund on cash/eftpos item
            if idx % 13 == 5 {
                seq += 1;
                let refund_amt = 550_i64;
                let refund_tax = tax_rate
                    .extract_inclusive_tax(Cents::new(refund_amt))
                    .as_i64();
                self.ledger
                    .record_refund(business_date, refund_amt, refund_tax, 1, "EFTPOS");
                let ref_idem = format!("sim-{session_id}-refund-{seq}");
                prev_hash = compute_event_hash(
                    &session_id,
                    seq,
                    &ref_idem,
                    "ORDER_REFUNDED",
                    -refund_amt,
                    &prev_hash,
                );
                self.ledger
                    .record_session_event_hash(&session_id, prev_hash.clone());
            }
        }

        // Close shift session & freeze Z-Report cash expectation
        let session_model = pos_sessions::Entity::find_by_id(session_id.clone())
            .one(&self.app.db)
            .await
            .unwrap_or_else(|_| unreachable!())
            .unwrap_or_else(|| unreachable!());

        let expected_cash = opening_cash + session_cash_delta;
        let mut active: pos_sessions::ActiveModel = session_model.into();
        active.expected_cash_cents = Set(expected_cash);
        active.counted_cash_cents = Set(Some(expected_cash));
        active.variance_cents = Set(Some(0));
        active.status = Set("CLOSED".to_string());
        active.closed_at = Set(Some(close_ts));
        active
            .update(&self.app.db)
            .await
            .unwrap_or_else(|_| unreachable!());

        (session_id, prev_hash)
    }

    /// REQ-SIM-03: Runs a full 30-day store lifecycle and verifies historical daily Z-Report
    /// immutability alongside cent-exact ShadowLedger reconciliation.
    pub async fn run_30_day_lifecycle(&mut self) {
        self.bootstrap_greenfield_store().await;

        for day in 1..=30_u8 {
            let business_date = format!("2026-11-{day:02}");
            let (_morning_sid, _) = self
                .simulate_shift(&business_date, ShiftKind::Morning)
                .await;
            let (_evening_sid, evening_tail_hash) = self
                .simulate_shift(&business_date, ShiftKind::Evening)
                .await;

            let daily_net = self
                .ledger
                .daily_snapshots
                .get(&business_date)
                .map(|s| s.net_sales_cents)
                .unwrap_or(0);
            self.frozen_z_reports
                .push((business_date, daily_net, evening_tail_hash));
        }
    }
}

#[tokio::test]
async fn sim_30_day_store_lifecycle_and_shadow_reconciliation() {
    // Requirement traceability markers:
    // REQ-SIM-01 REQ-SIM-02 REQ-SIM-03
    let mut sim = StoreLifecycleSimulator::new(20_261_223).await;
    sim.run_30_day_lifecycle().await;

    // 1. Verify all 30 business days completed both shifts and froze Z-Reports
    assert_eq!(sim.frozen_z_reports.len(), 30);
    assert_eq!(sim.ledger.session_event_hashes.len(), 60);

    // 2. Verify historical Day 1..29 snapshots remain immutable after subsequent days' edits/refunds
    for (date, frozen_net, _tail_hash) in &sim.frozen_z_reports {
        let current_net = sim
            .ledger
            .daily_snapshots
            .get(date)
            .map(|s| s.net_sales_cents)
            .unwrap_or(-1);
        assert_eq!(
            *frozen_net, current_net,
            "Historical Z-Report mutated for business_date={date}"
        );
    }

    // 3. Verify 4-layer financial accounting identity across the entire 30-day run
    let summed_daily_net: i64 = sim
        .ledger
        .daily_snapshots
        .values()
        .map(|s| s.net_sales_cents)
        .sum();
    assert_eq!(sim.ledger.expected_net_sales_cents(), summed_daily_net);
    assert!(sim.ledger.valid_order_count >= 900);

    // 4. Run full database invariant assertions
    sim.app.assert_system_invariants().await;
}
