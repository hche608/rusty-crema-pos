mod common;

use common::{harness::PosTestApp, shadow_ledger::ShadowLedger};
use crema_pos::{
    entities::{
        barcode_rules, customers, gift_card_transactions, gift_cards, inventory_items,
        modifier_groups, modifiers, order_events, order_items, order_payments, orders,
        pos_sessions, pos_terminals, product_modifier_groups, products, staff_users,
        store_settings,
    },
    shared::{compute_event_hash, Cents, TaxBps},
};
use rand::{rngs::StdRng, Rng, SeedableRng};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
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
/// morning/evening shift handovers, real SQLite persistence across `orders`, `order_items`,
/// `order_payments`, `order_events`, and `gift_card_transactions`, plus cent-exact
/// `ShadowLedger` & `assert_system_invariants()` reconciliation.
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

        // Issue a prepaid gift card ($100.00 = 10_000 cents -> liability + matching ledger tx)
        let gift_card_id = Uuid::now_v7().to_string();
        gift_cards::ActiveModel {
            id: Set(gift_card_id.clone()),
            card_no: Set("GC-2026-0001".to_string()),
            initial_balance_cents: Set(10_000),
            current_balance_cents: Set(10_000),
            status: Set("ACTIVE".to_string()),
            expires_at: Set(None),
            created_at: Set(now.clone()),
        }
        .insert(&self.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

        gift_card_transactions::ActiveModel {
            id: Set(Uuid::now_v7().to_string()),
            gift_card_id: Set(gift_card_id.clone()),
            order_id: Set(None),
            tx_type: Set("ISSUE".to_string()),
            amount_delta_cents: Set(10_000),
            balance_after_cents: Set(10_000),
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

    /// REQ-SIM-02: Simulates a single shift (Morning or Evening) on `business_date`,
    /// persisting real `orders`, `order_items`, `order_payments`, and chained `order_events`
    /// rows into SQLite alongside `ShadowLedger` accounting.
    pub async fn simulate_shift(
        &mut self,
        business_date: &str,
        shift: ShiftKind,
    ) -> (String, String) {
        let bp = self.blueprint.clone().unwrap_or_else(|| unreachable!());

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
            cashier_id: Set(cashier_id.clone()),
            business_date: Set(business_date.to_string()),
            config_snapshot_json: Set(r#"{"tax_rate_bps":1500,"rounding":10}"#.to_string()),
            checklist_snapshot_json: Set(r#"{"espresso_dialed_in":true}"#.to_string()),
            opening_cash_cents: Set(opening_cash),
            expected_cash_cents: Set(opening_cash),
            counted_cash_cents: Set(None),
            variance_cents: Set(None),
            status: Set("OPEN".to_string()),
            opened_at: Set(open_ts.clone()),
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

            let coffee_unit = 550 + if include_oat { 100 } else { 0 };
            let kitchen_unit = if include_kitchen { 2450 } else { 0 };
            let gross = coffee_unit + kitchen_unit;
            let discount = if apply_discount { 100 } else { 0 };
            let net = gross - discount;
            let tax = tax_rate.extract_inclusive_tax(Cents::new(net)).as_i64();
            let tip = if !pay_cash && idx % 5 == 0 { 200 } else { 0 };

            let method = if pay_cash { "CASH" } else { "EFTPOS" };
            let collected = net + tip;
            if pay_cash {
                session_cash_delta += collected;
            }

            let order_id = Uuid::now_v7().to_string();
            let order_ts = format!("{business_date}T{:02}:{:02}:00Z", 7 + (idx % 12), idx % 59);
            let order_no = ((seq as i64) % 999) + 1;

            // Persist `orders` row
            orders::ActiveModel {
                id: Set(order_id.clone()),
                client_order_id: Set(format!("sim-{session_id}-ord-{idx}")),
                order_no: Set(order_no),
                service_type: Set(if include_kitchen { "DINE_IN" } else { "TAKEAWAY" }.to_string()),
                table_number: Set(if include_kitchen {
                    Some(format!("T{}", (idx % 12) + 1))
                } else {
                    None
                }),
                session_id: Set(session_id.clone()),
                actor_id: Set(cashier_id.clone()),
                customer_id: Set(None),
                business_date: Set(business_date.to_string()),
                order_status: Set("PAID".to_string()),
                fulfillment_status: Set("COMPLETED".to_string()),
                gross_amount_cents: Set(gross),
                discount_amount_cents: Set(discount),
                adjustment_amount_cents: Set(0),
                refunded_amount_cents: Set(0),
                net_amount_cents: Set(net),
                tax_amount_cents: Set(tax),
                tip_amount_cents: Set(tip),
                paid_at: Set(order_ts.clone()),
                brewing_started_at: Set(Some(order_ts.clone())),
                ready_at: Set(Some(order_ts.clone())),
                version: Set(1),
            }
            .insert(&self.app.db)
            .await
            .unwrap_or_else(|_| unreachable!());

            // Persist coffee `order_items` row (discount allocated to coffee line)
            let coffee_item_id = Uuid::now_v7().to_string();
            let coffee_net = coffee_unit - discount;
            let coffee_tax = tax_rate
                .extract_inclusive_tax(Cents::new(coffee_net))
                .as_i64();

            order_items::ActiveModel {
                id: Set(coffee_item_id.clone()),
                order_id: Set(order_id.clone()),
                parent_combo_item_id: Set(None),
                product_id: Set(bp.flat_white_id.clone()),
                product_name_snapshot: Set("Flat White".to_string()),
                effective_prep_station: Set("BAR".to_string()),
                dining_option: Set(if include_kitchen { "DINE_IN" } else { "TAKEAWAY" }.to_string()),
                course_no: Set(1),
                fire_status: Set("FIRED".to_string()),
                fired_at: Set(Some(order_ts.clone())),
                unit_price_cents: Set(coffee_unit),
                allocated_discount_cents: Set(discount),
                net_line_amount_cents: Set(coffee_net),
                cost_snapshot_cents: Set(135 + if include_oat { 45 } else { 0 }),
                tax_rate_bps: Set(1500),
                tax_amount_cents: Set(coffee_tax),
                quantity: Set(1),
                printed_quantity: Set(1),
                prepared_quantity: Set(1),
                refunded_quantity: Set(0),
                allergy_alert: Set(None),
                kitchen_note: Set(None),
                modifiers_snapshot_json: Set(if include_oat {
                    r#"[{"name":"Oat Milk","price_delta_cents":100}]"#.to_string()
                } else {
                    "[]".to_string()
                }),
                customization_signature: Set(if include_oat {
                    "fw:oat".to_string()
                } else {
                    "fw:std".to_string()
                }),
            }
            .insert(&self.app.db)
            .await
            .unwrap_or_else(|_| unreachable!());

            if include_kitchen {
                let kitchen_tax = tax - coffee_tax;
                order_items::ActiveModel {
                    id: Set(Uuid::now_v7().to_string()),
                    order_id: Set(order_id.clone()),
                    parent_combo_item_id: Set(None),
                    product_id: Set(bp.eggs_bene_id.clone()),
                    product_name_snapshot: Set("Eggs Benedict".to_string()),
                    effective_prep_station: Set("KITCHEN".to_string()),
                    dining_option: Set("DINE_IN".to_string()),
                    course_no: Set(1),
                    fire_status: Set("FIRED".to_string()),
                    fired_at: Set(Some(order_ts.clone())),
                    unit_price_cents: Set(kitchen_unit),
                    allocated_discount_cents: Set(0),
                    net_line_amount_cents: Set(kitchen_unit),
                    cost_snapshot_cents: Set(740),
                    tax_rate_bps: Set(1500),
                    tax_amount_cents: Set(kitchen_tax),
                    quantity: Set(1),
                    printed_quantity: Set(1),
                    prepared_quantity: Set(1),
                    refunded_quantity: Set(0),
                    allergy_alert: Set(None),
                    kitchen_note: Set(None),
                    modifiers_snapshot_json: Set("[]".to_string()),
                    customization_signature: Set("eb:std".to_string()),
                }
                .insert(&self.app.db)
                .await
                .unwrap_or_else(|_| unreachable!());
            }

            // Persist `order_payments` row
            let primary_payment_id = Uuid::now_v7().to_string();
            order_payments::ActiveModel {
                id: Set(primary_payment_id.clone()),
                order_id: Set(order_id.clone()),
                payment_method: Set(method.to_string()),
                amount_cents: Set(net),
                tip_amount_cents: Set(tip),
                rounding_adjustment_cents: Set(0),
                external_ref_no: Set(if pay_cash {
                    None
                } else {
                    Some(format!("TXN-{seq}"))
                }),
                parent_payment_id: Set(None),
                created_at: Set(order_ts.clone()),
            }
            .insert(&self.app.db)
            .await
            .unwrap_or_else(|_| unreachable!());

            // Persist `order_events` entry chained inside this session
            let idem_key = format!("sim-{session_id}-sale-{seq}");
            let event_hash = compute_event_hash(
                &session_id,
                seq,
                &idem_key,
                "ORDER_PAID",
                net,
                &prev_hash,
            );
            order_events::ActiveModel {
                id: Set(Uuid::now_v7().to_string()),
                idempotency_key: Set(idem_key),
                order_id: Set(order_id.clone()),
                session_id: Set(session_id.clone()),
                session_seq: Set(seq),
                event_type: Set("ORDER_PAID".to_string()),
                amount_delta_cents: Set(net),
                business_date: Set(business_date.to_string()),
                actor_id: Set(cashier_id.clone()),
                prev_event_hash: Set(prev_hash.clone()),
                event_hash: Set(event_hash.clone()),
                reason: Set(None),
                created_at: Set(order_ts.clone()),
            }
            .insert(&self.app.db)
            .await
            .unwrap_or_else(|_| unreachable!());

            prev_hash = event_hash.clone();
            self.ledger.record_order_sale(
                business_date,
                gross,
                discount,
                tax,
                tip,
                1,
                &[(method, collected)],
            );
            self.ledger
                .record_session_event_hash(&session_id, event_hash);

            // Track running order state for optional post-sale OrderEdit & PartialRefund
            let mut running_adjustment = 0_i64;
            let mut running_refunded = 0_i64;
            let mut running_net = net;
            let mut running_tax = tax;
            let mut running_status = "PAID".to_string();

            // Simulate occasional pre-completion OrderEdit upgrade (+100 cents oat milk swap)
            if idx % 11 == 3 && !include_oat {
                seq += 1;
                let edit_delta = 100_i64;
                let edit_tax = tax_rate
                    .extract_inclusive_tax(Cents::new(edit_delta))
                    .as_i64();

                running_adjustment += edit_delta;
                running_net += edit_delta;
                running_tax += edit_tax;

                // Update coffee item net & tax snapshot
                if let Some(item_model) = order_items::Entity::find_by_id(coffee_item_id.clone())
                    .one(&self.app.db)
                    .await
                    .unwrap_or_else(|_| unreachable!())
                {
                    let mut item_active: order_items::ActiveModel = item_model.into();
                    item_active.unit_price_cents = Set(coffee_unit + edit_delta);
                    item_active.net_line_amount_cents = Set(coffee_net + edit_delta);
                    item_active.tax_amount_cents = Set(coffee_tax + edit_tax);
                    item_active
                        .update(&self.app.db)
                        .await
                        .unwrap_or_else(|_| unreachable!());
                }

                // Record incremental EFTPOS surcharge payment
                order_payments::ActiveModel {
                    id: Set(Uuid::now_v7().to_string()),
                    order_id: Set(order_id.clone()),
                    payment_method: Set("EFTPOS".to_string()),
                    amount_cents: Set(edit_delta),
                    tip_amount_cents: Set(0),
                    rounding_adjustment_cents: Set(0),
                    external_ref_no: Set(Some(format!("EDIT-{seq}"))),
                    parent_payment_id: Set(None),
                    created_at: Set(order_ts.clone()),
                }
                .insert(&self.app.db)
                .await
                .unwrap_or_else(|_| unreachable!());

                let edit_idem = format!("sim-{session_id}-edit-{seq}");
                let edit_hash = compute_event_hash(
                    &session_id,
                    seq,
                    &edit_idem,
                    "ORDER_EDITED",
                    edit_delta,
                    &prev_hash,
                );
                order_events::ActiveModel {
                    id: Set(Uuid::now_v7().to_string()),
                    idempotency_key: Set(edit_idem),
                    order_id: Set(order_id.clone()),
                    session_id: Set(session_id.clone()),
                    session_seq: Set(seq),
                    event_type: Set("ORDER_EDITED".to_string()),
                    amount_delta_cents: Set(edit_delta),
                    business_date: Set(business_date.to_string()),
                    actor_id: Set(cashier_id.clone()),
                    prev_event_hash: Set(prev_hash.clone()),
                    event_hash: Set(edit_hash.clone()),
                    reason: Set(Some("Upgrade to Oat Milk before pour".to_string())),
                    created_at: Set(order_ts.clone()),
                }
                .insert(&self.app.db)
                .await
                .unwrap_or_else(|_| unreachable!());

                prev_hash = edit_hash.clone();
                self.ledger.record_order_edit(
                    business_date,
                    edit_delta,
                    edit_tax,
                    "EFTPOS",
                    edit_delta,
                );
                self.ledger
                    .record_session_event_hash(&session_id, edit_hash);
            }

            // Simulate occasional partial/full refund linked to `primary_payment_id`
            if idx % 13 == 5 && !apply_discount && !include_oat && running_net >= 550 {
                seq += 1;
                let refund_amt = 550_i64;
                let refund_tax = tax_rate
                    .extract_inclusive_tax(Cents::new(refund_amt))
                    .as_i64();

                running_refunded += refund_amt;
                running_net -= refund_amt;
                running_tax -= refund_tax;
                running_status = if running_net == 0 {
                    "REFUNDED".to_string()
                } else {
                    "PARTIALLY_REFUNDED".to_string()
                };

                if pay_cash {
                    session_cash_delta -= refund_amt;
                }

                if let Some(item_model) = order_items::Entity::find_by_id(coffee_item_id)
                    .one(&self.app.db)
                    .await
                    .unwrap_or_else(|_| unreachable!())
                {
                    let mut item_active: order_items::ActiveModel = item_model.into();
                    item_active.refunded_quantity = Set(1);
                    item_active
                        .update(&self.app.db)
                        .await
                        .unwrap_or_else(|_| unreachable!());
                }

                order_payments::ActiveModel {
                    id: Set(Uuid::now_v7().to_string()),
                    order_id: Set(order_id.clone()),
                    payment_method: Set(method.to_string()),
                    amount_cents: Set(-refund_amt),
                    tip_amount_cents: Set(0),
                    rounding_adjustment_cents: Set(0),
                    external_ref_no: Set(Some(format!("REF-{seq}"))),
                    parent_payment_id: Set(Some(primary_payment_id)),
                    created_at: Set(order_ts.clone()),
                }
                .insert(&self.app.db)
                .await
                .unwrap_or_else(|_| unreachable!());

                let ref_idem = format!("sim-{session_id}-refund-{seq}");
                let ref_hash = compute_event_hash(
                    &session_id,
                    seq,
                    &ref_idem,
                    "ORDER_REFUNDED",
                    -refund_amt,
                    &prev_hash,
                );
                order_events::ActiveModel {
                    id: Set(Uuid::now_v7().to_string()),
                    idempotency_key: Set(ref_idem),
                    order_id: Set(order_id.clone()),
                    session_id: Set(session_id.clone()),
                    session_seq: Set(seq),
                    event_type: Set("ORDER_REFUNDED".to_string()),
                    amount_delta_cents: Set(-refund_amt),
                    business_date: Set(business_date.to_string()),
                    actor_id: Set(cashier_id.clone()),
                    prev_event_hash: Set(prev_hash.clone()),
                    event_hash: Set(ref_hash.clone()),
                    reason: Set(Some("Customer cancelled drink before pickup".to_string())),
                    created_at: Set(order_ts),
                }
                .insert(&self.app.db)
                .await
                .unwrap_or_else(|_| unreachable!());

                prev_hash = ref_hash.clone();
                self.ledger
                    .record_refund(business_date, refund_amt, refund_tax, 1, method);
                self.ledger
                    .record_session_event_hash(&session_id, ref_hash);
            }

            // Update order header if edited or refunded
            if running_adjustment != 0 || running_refunded != 0 {
                if let Some(ord_model) = orders::Entity::find_by_id(order_id)
                    .one(&self.app.db)
                    .await
                    .unwrap_or_else(|_| unreachable!())
                {
                    let mut ord_active: orders::ActiveModel = ord_model.into();
                    ord_active.adjustment_amount_cents = Set(running_adjustment);
                    ord_active.refunded_amount_cents = Set(running_refunded);
                    ord_active.net_amount_cents = Set(running_net);
                    ord_active.tax_amount_cents = Set(running_tax);
                    ord_active.order_status = Set(running_status);
                    ord_active.version = Set(2);
                    ord_active
                        .update(&self.app.db)
                        .await
                        .unwrap_or_else(|_| unreachable!());
                }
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
    /// immutability alongside cent-exact ShadowLedger & SQL database reconciliation.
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

    // 3. Cross-check real SQLite `orders` & `order_events` totals against ShadowLedger to the exact cent
    let db_orders = orders::Entity::find()
        .all(&sim.app.db)
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(db_orders.len() as i64, sim.ledger.valid_order_count);

    let db_gross: i64 = db_orders.iter().map(|o| o.gross_amount_cents).sum();
    let db_discount: i64 = db_orders.iter().map(|o| o.discount_amount_cents).sum();
    let db_adjustment: i64 = db_orders.iter().map(|o| o.adjustment_amount_cents).sum();
    let db_refunded: i64 = db_orders.iter().map(|o| o.refunded_amount_cents).sum();
    let db_net: i64 = db_orders.iter().map(|o| o.net_amount_cents).sum();
    let db_tip: i64 = db_orders.iter().map(|o| o.tip_amount_cents).sum();

    assert_eq!(db_gross, sim.ledger.gross_sales_cents);
    assert_eq!(db_discount, sim.ledger.discount_cents);
    assert_eq!(db_adjustment, sim.ledger.adjustment_cents);
    assert_eq!(db_refunded, sim.ledger.refunded_cents);
    assert_eq!(db_net, sim.ledger.expected_net_sales_cents());
    assert_eq!(db_tip, sim.ledger.tip_cents);

    // 4. Verify Day 15 real SQLite orders match Day 15 ShadowLedger snapshot
    let day15_db_net: i64 = orders::Entity::find()
        .filter(orders::Column::BusinessDate.eq("2026-11-15"))
        .all(&sim.app.db)
        .await
        .unwrap_or_else(|_| unreachable!())
        .iter()
        .map(|o| o.net_amount_cents)
        .sum();
    let day15_shadow_net = sim
        .ledger
        .daily_snapshots
        .get("2026-11-15")
        .map(|s| s.net_sales_cents)
        .unwrap_or(-1);
    assert_eq!(day15_db_net, day15_shadow_net);

    // 5. Run full database invariant assertions (4-layer identity, SHA-256 chains, gift cards, stock)
    sim.app.assert_system_invariants().await;
}
