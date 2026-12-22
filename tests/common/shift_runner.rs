//! Single-shift order, payment, refund, and hash-chain runner for REQ-SIM-02.

use super::{blueprint::StoreBlueprint, shadow_ledger::ShadowLedger};
use crema_pos::{
    entities::{order_events, order_items, order_payments, orders, pos_sessions},
    shared::{compute_event_hash, Cents, TaxBps},
};
use rand::{rngs::StdRng, Rng};
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, Set};
use uuid::Uuid;

#[derive(Debug, Clone, Copy)]
pub enum ShiftKind {
    Morning,
    Evening,
}

struct ShiftCtx<'a> {
    db: &'a DatabaseConnection,
    ledger: &'a mut ShadowLedger,
    bp: &'a StoreBlueprint,
    session_id: &'a str,
    cashier_id: &'a str,
    business_date: &'a str,
    seq: i64,
    prev_hash: String,
    cash_delta: i64,
}

pub async fn run_single_shift(
    db: &DatabaseConnection,
    ledger: &mut ShadowLedger,
    rng: &mut StdRng,
    bp: &StoreBlueprint,
    business_date: &str,
    shift: ShiftKind,
) -> (String, String) {
    let (cashier_id, open_ts, close_ts, base_orders) = match shift {
        ShiftKind::Morning => (&bp.barista_id, format!("{business_date}T06:30:00Z"), format!("{business_date}T14:00:00Z"), 18),
        ShiftKind::Evening => (&bp.manager_id, format!("{business_date}T13:55:00Z"), format!("{business_date}T21:30:00Z"), 12),
    };

    let session_id = Uuid::now_v7().to_string();
    open_sim_session(db, &bp.terminal_id, cashier_id, &session_id, business_date, &open_ts).await;

    let mut ctx = ShiftCtx {
        db,
        ledger,
        bp,
        session_id: &session_id,
        cashier_id,
        business_date,
        seq: 0,
        prev_hash: "GENESIS".into(),
        cash_delta: 0,
    };

    let order_count = base_orders + rng.random_range(0..=4);
    for idx in 0..order_count {
        simulate_order_cycle(&mut ctx, rng, idx).await;
    }

    close_sim_session(db, &session_id, 30_000 + ctx.cash_delta, &close_ts).await;
    (session_id, ctx.prev_hash)
}

async fn simulate_order_cycle(ctx: &mut ShiftCtx<'_>, rng: &mut StdRng, idx: usize) {
    let include_oat = rng.random_bool(0.35);
    let include_kitchen = rng.random_bool(0.25);
    let discount = if idx % 7 == 0 { 100 } else { 0 };
    let pay_cash = rng.random_bool(0.40);
    let method = if pay_cash { "CASH" } else { "EFTPOS" };

    let coffee_unit = 550 + if include_oat { 100 } else { 0 };
    let gross = coffee_unit + if include_kitchen { 2450 } else { 0 };
    let net = gross - discount;
    let tax = TaxBps::new(1500).extract_inclusive_tax(Cents::new(net)).as_i64();
    let tip = if !pay_cash && idx % 5 == 0 { 200 } else { 0 };
    if pay_cash {
        ctx.cash_delta += net + tip;
    }

    let order_id = Uuid::now_v7().to_string();
    let pay_id = Uuid::now_v7().to_string();
    let ts = format!("{}T{:02}:{:02}:00Z", ctx.business_date, 7 + (idx % 12), idx % 59);

    persist_base_order(ctx, &order_id, &pay_id, idx, gross, discount, net, tax, tip, method, &ts).await;
    append_sim_event(ctx, &order_id, "ORDER_PAID", net, &ts).await;
    ctx.ledger.record_order_sale(ctx.business_date, gross, discount, tax, tip, 1, &[(method, net + tip)]);

    if idx % 13 == 5 && discount == 0 && !include_oat && net >= 550 {
        apply_sim_refund(ctx, &order_id, &pay_id, net, tax, method, pay_cash, &ts).await;
    }
}

async fn persist_base_order(
    ctx: &ShiftCtx<'_>,
    order_id: &str,
    pay_id: &str,
    idx: usize,
    gross: i64,
    discount: i64,
    net: i64,
    tax: i64,
    tip: i64,
    method: &str,
    ts: &str,
) {
    orders::ActiveModel {
        id: Set(order_id.into()),
        client_order_id: Set(format!("sim-{}-ord-{idx}", ctx.session_id)),
        order_no: Set((idx as i64) + 1),
        service_type: Set("TAKEAWAY".into()),
        table_number: Set(None),
        session_id: Set(ctx.session_id.into()),
        actor_id: Set(ctx.cashier_id.into()),
        customer_id: Set(None),
        business_date: Set(ctx.business_date.into()),
        order_status: Set("PAID".into()),
        fulfillment_status: Set("COMPLETED".into()),
        gross_amount_cents: Set(gross),
        discount_amount_cents: Set(discount),
        adjustment_amount_cents: Set(0),
        refunded_amount_cents: Set(0),
        net_amount_cents: Set(net),
        tax_amount_cents: Set(tax),
        tip_amount_cents: Set(tip),
        paid_at: Set(ts.into()),
        brewing_started_at: Set(Some(ts.into())),
        ready_at: Set(Some(ts.into())),
        version: Set(1),
    }
    .insert(ctx.db)
    .await
    .unwrap();

    persist_coffee_line_and_payment(ctx, order_id, pay_id, gross, discount, net, tax, tip, method, ts).await;
}

async fn persist_coffee_line_and_payment(
    ctx: &ShiftCtx<'_>,
    order_id: &str,
    pay_id: &str,
    gross: i64,
    discount: i64,
    net: i64,
    tax: i64,
    tip: i64,
    method: &str,
    ts: &str,
) {
    order_items::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        order_id: Set(order_id.into()),
        parent_combo_item_id: Set(None),
        product_id: Set(ctx.bp.flat_white_id.clone()),
        product_name_snapshot: Set("Flat White".into()),
        effective_prep_station: Set("BAR".into()),
        dining_option: Set("TAKEAWAY".into()),
        course_no: Set(1),
        fire_status: Set("FIRED".into()),
        fired_at: Set(Some(ts.into())),
        unit_price_cents: Set(gross),
        allocated_discount_cents: Set(discount),
        net_line_amount_cents: Set(net),
        cost_snapshot_cents: Set(135),
        tax_rate_bps: Set(1500),
        tax_amount_cents: Set(tax),
        quantity: Set(1),
        printed_quantity: Set(1),
        prepared_quantity: Set(1),
        refunded_quantity: Set(0),
        allergy_alert: Set(None),
        kitchen_note: Set(None),
        modifiers_snapshot_json: Set("[]".into()),
        customization_signature: Set("fw:std".into()),
    }
    .insert(ctx.db)
    .await
    .unwrap();

    order_payments::ActiveModel {
        id: Set(pay_id.into()),
        order_id: Set(order_id.into()),
        payment_method: Set(method.into()),
        amount_cents: Set(net),
        tip_amount_cents: Set(tip),
        rounding_adjustment_cents: Set(0),
        external_ref_no: Set(None),
        parent_payment_id: Set(None),
        created_at: Set(ts.into()),
    }
    .insert(ctx.db)
    .await
    .unwrap();
}

async fn apply_sim_refund(
    ctx: &mut ShiftCtx<'_>,
    order_id: &str,
    pay_id: &str,
    net: i64,
    tax: i64,
    method: &str,
    pay_cash: bool,
    ts: &str,
) {
    let refund_amt = 550_i64;
    let refund_tax = TaxBps::new(1500).extract_inclusive_tax(Cents::new(refund_amt)).as_i64();
    if pay_cash {
        ctx.cash_delta -= refund_amt;
    }

    order_payments::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        order_id: Set(order_id.into()),
        payment_method: Set(method.into()),
        amount_cents: Set(-refund_amt),
        tip_amount_cents: Set(0),
        rounding_adjustment_cents: Set(0),
        external_ref_no: Set(None),
        parent_payment_id: Set(Some(pay_id.into())),
        created_at: Set(ts.into()),
    }
    .insert(ctx.db)
    .await
    .unwrap();

    let ord = orders::Entity::find_by_id(order_id).one(ctx.db).await.unwrap().unwrap();
    let mut active: orders::ActiveModel = ord.into();
    active.refunded_amount_cents = Set(refund_amt);
    active.net_amount_cents = Set(net - refund_amt);
    active.tax_amount_cents = Set(tax - refund_tax);
    active.order_status = Set(if net == refund_amt { "REFUNDED" } else { "PARTIALLY_REFUNDED" }.into());
    active.update(ctx.db).await.unwrap();

    append_sim_event(ctx, order_id, "ORDER_REFUNDED", -refund_amt, ts).await;
    ctx.ledger.record_refund(ctx.business_date, refund_amt, refund_tax, 1, method);
}

async fn append_sim_event(ctx: &mut ShiftCtx<'_>, order_id: &str, ev_type: &str, delta: i64, ts: &str) {
    ctx.seq += 1;
    let idem = format!("sim-{}-{ev_type}-{}", ctx.session_id, ctx.seq);
    let hash = compute_event_hash(ctx.session_id, ctx.seq, &idem, ev_type, delta, &ctx.prev_hash);
    order_events::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        idempotency_key: Set(idem),
        order_id: Set(order_id.into()),
        session_id: Set(ctx.session_id.into()),
        session_seq: Set(ctx.seq),
        event_type: Set(ev_type.into()),
        amount_delta_cents: Set(delta),
        business_date: Set(ctx.business_date.into()),
        actor_id: Set(ctx.cashier_id.into()),
        prev_event_hash: Set(ctx.prev_hash.clone()),
        event_hash: Set(hash.clone()),
        reason: Set(None),
        created_at: Set(ts.into()),
    }
    .insert(ctx.db)
    .await
    .unwrap();
    ctx.prev_hash = hash.clone();
    ctx.ledger.record_session_event_hash(ctx.session_id, hash);
}

async fn open_sim_session(db: &DatabaseConnection, term_id: &str, cashier_id: &str, sid: &str, date: &str, ts: &str) {
    pos_sessions::ActiveModel {
        id: Set(sid.into()),
        terminal_id: Set(term_id.into()),
        cashier_id: Set(cashier_id.into()),
        business_date: Set(date.into()),
        config_snapshot_json: Set("{}".into()),
        checklist_snapshot_json: Set("{}".into()),
        opening_cash_cents: Set(30_000),
        expected_cash_cents: Set(30_000),
        counted_cash_cents: Set(None),
        variance_cents: Set(None),
        status: Set("OPEN".into()),
        opened_at: Set(ts.into()),
        closed_at: Set(None),
    }
    .insert(db)
    .await
    .unwrap();
}

async fn close_sim_session(db: &DatabaseConnection, sid: &str, expected: i64, ts: &str) {
    let model = pos_sessions::Entity::find_by_id(sid).one(db).await.unwrap().unwrap();
    let mut active: pos_sessions::ActiveModel = model.into();
    active.expected_cash_cents = Set(expected);
    active.counted_cash_cents = Set(Some(expected));
    active.variance_cents = Set(Some(0));
    active.status = Set("CLOSED".into());
    active.closed_at = Set(Some(ts.into()));
    active.update(db).await.unwrap();
}
