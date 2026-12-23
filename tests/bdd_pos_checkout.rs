mod common;

use chrono::{Duration, TimeZone, Utc};
use common::harness::PosTestApp;
use crema_pos::entities::{pos_terminals, products, staff_users, store_settings};
use crema_pos::order::{
    create_order, edit_order_before_completion, refund_order, upsert_parked_cart,
    CheckoutLineInput, CheckoutPaymentInput, CreateOrderRequest, OrderEditRequest, OrderError,
    ParkCartRequest, RefundLineInput, RefundOrderRequest,
};
use crema_pos::session::{open_session, OpenSessionRequest};
use crema_pos::shared::{Cents, TaxBps};
use sea_orm::{ActiveModelTrait, Set};
use uuid::Uuid;

// Requirement traceability markers:
// REQ-POS-01 REQ-POS-02 REQ-POS-03 REQ-POS-04 REQ-POS-05 REQ-POS-06 REQ-POS-07

async fn seed_pos_fixture(
    app: &PosTestApp,
    base_ts: chrono::DateTime<Utc>,
) -> (String, String, String, String) {
    let now_iso = base_ts.to_rfc3339();
    let term_id = Uuid::now_v7().to_string();
    let staff_id = Uuid::now_v7().to_string();
    let coffee_id = Uuid::now_v7().to_string();
    let food_id = Uuid::now_v7().to_string();

    store_settings::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        store_name: Set("CremaPOS".into()),
        timezone: Set("Pacific/Auckland".into()),
        business_day_cutoff_time: Set("03:00".into()),
        tax_mode: Set("INCLUSIVE".into()),
        default_tax_rate_bps: Set(1500),
        cash_rounding_cents: Set(10),
        deployment_mode: Set("SINGLE_STATION".into()),
        updated_at: Set(now_iso.clone()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    pos_terminals::ActiveModel {
        id: Set(term_id.clone()),
        name: Set("Main POS".into()),
        default_station: Set("BAR".into()),
        printer_device_uri: Set(None),
        drawer_port_uri: Set(None),
        created_at: Set(now_iso.clone()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    staff_users::ActiveModel {
        id: Set(staff_id.clone()),
        name: Set("Sam".into()),
        pin_hash: Set("hash".into()),
        role: Set("MANAGER".into()),
        hourly_rate_cents: Set(3000),
        archived_at: Set(None),
        created_at: Set(now_iso.clone()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    for (id, name, price, station) in [(&coffee_id, "Flat White", 550, "BAR"), (&food_id, "Eggs Benedict", 2450, "KITCHEN")] {
        products::ActiveModel {
            id: Set(id.clone()),
            name: Set(name.into()),
            product_type: Set("SINGLE".into()),
            base_price_cents: Set(price),
            estimated_cost_cents: Set(150),
            tax_rate_bps: Set(1500),
            prep_station: Set(station.into()),
            daily_stock_remaining: Set(None),
            barcode: Set(None),
            recipe_guide_markdown: Set(None),
            is_sold_out: Set(false),
            archived_at: Set(None),
            created_at: Set(now_iso.clone()),
        }
        .insert(&app.db)
        .await
        .unwrap();
    }

    let sess = open_session(&app.db, OpenSessionRequest {
        terminal_id: term_id,
        cashier_id: staff_id.clone(),
        opening_cash_cents: Cents::new(20_000),
        checklist_snapshot_json: "{}".into(),
        opened_at: base_ts,
    }).await.unwrap();

    (sess.id, staff_id, coffee_id, food_id)
}

#[tokio::test]
async fn req_pos_01_to_07_end_to_end_checkout_edit_and_refund() {
    let app = PosTestApp::new().await;
    let t0 = Utc.with_ymd_and_hms(2026, 12, 20, 21, 0, 0).unwrap();
    let (session_id, staff_id, coffee_id, food_id) = seed_pos_fixture(&app, t0).await;

    verify_parked_cart_optimistic_lock(&app, &session_id, t0).await;
    let snap = create_split_tender_order(&app, &session_id, &staff_id, &coffee_id, &food_id, t0).await;
    verify_order_edit_and_partial_refund(&app, &snap, &staff_id, &coffee_id, t0).await;

    app.assert_system_invariants().await;
}

async fn verify_parked_cart_optimistic_lock(
    app: &PosTestApp,
    session_id: &str,
    t0: chrono::DateTime<Utc>,
) {
    let cart = upsert_parked_cart(&app.db, ParkCartRequest {
        id: None,
        session_id: session_id.into(),
        label: "Table 4".into(),
        items_json: r#"[{"sku":"FW"}]"#.into(),
        expected_version: 0,
        updated_at: t0,
    }).await.unwrap();
    assert_eq!(cart.version, 1);

    let conflict = upsert_parked_cart(&app.db, ParkCartRequest {
        id: Some(cart.id),
        session_id: session_id.into(),
        label: "Table 4 Stale".into(),
        items_json: "[]".into(),
        expected_version: 0,
        updated_at: t0,
    }).await;
    assert!(matches!(conflict, Err(OrderError::ParkedCartVersionConflict(_))));
}

async fn create_split_tender_order(
    app: &PosTestApp,
    session_id: &str,
    staff_id: &str,
    coffee_id: &str,
    food_id: &str,
    t0: chrono::DateTime<Utc>,
) -> crema_pos::order::OrderSnapshot {
    let req = CreateOrderRequest {
        client_order_id: "pos-client-001".into(),
        session_id: session_id.into(),
        actor_id: staff_id.into(),
        customer_id: None,
        service_type: "DINE_IN".into(),
        table_number: Some("T4".into()),
        discount: Cents::new(100),
        lines: vec![
            CheckoutLineInput {
                product_id: coffee_id.into(),
                product_name: "Flat White".into(),
                prep_station: "BAR".into(),
                dining_option: "DINE_IN".into(),
                unit_price: Cents::new(550),
                estimated_cost: Cents::new(135),
                tax_rate: TaxBps::new(1500),
                quantity: 1,
                modifiers_json: "[]".into(),
                signature: "fw:std".into(),
            },
            CheckoutLineInput {
                product_id: food_id.into(),
                product_name: "Eggs Benedict".into(),
                prep_station: "KITCHEN".into(),
                dining_option: "DINE_IN".into(),
                unit_price: Cents::new(2450),
                estimated_cost: Cents::new(740),
                tax_rate: TaxBps::new(1500),
                quantity: 1,
                modifiers_json: "[]".into(),
                signature: "eb:std".into(),
            },
        ],
        payments: vec![
            CheckoutPaymentInput { method: "EFTPOS".into(), amount: Cents::new(2000), tip: Cents::new(200), external_ref_no: None },
            CheckoutPaymentInput { method: "CASH".into(), amount: Cents::new(900), tip: Cents::ZERO, external_ref_no: None },
        ],
        paid_at: t0 + Duration::minutes(5),
    };
    let snap = create_order(&app.db, req.clone()).await.unwrap();
    let retry = create_order(&app.db, req).await.unwrap();
    assert_eq!(snap.order.id, retry.order.id);
    snap
}

async fn verify_order_edit_and_partial_refund(
    app: &PosTestApp,
    snap: &crema_pos::order::OrderSnapshot,
    staff_id: &str,
    coffee_id: &str,
    t0: chrono::DateTime<Utc>,
) {
    let coffee_line = snap.items.iter().find(|i| i.product_id == coffee_id).unwrap();
    let edited = edit_order_before_completion(&app.db, OrderEditRequest {
        order_id: snap.order.id.clone(),
        item_id: coffee_line.id.clone(),
        new_quantity: 2,
        additional_payment: CheckoutPaymentInput { method: "EFTPOS".into(), amount: Cents::new(550), tip: Cents::ZERO, external_ref_no: None },
        actor_id: staff_id.into(),
        idempotency_key: "edit-001".into(),
        edited_at: t0 + Duration::minutes(7),
    }).await.unwrap();
    assert_eq!(edited.order.net_amount_cents, 3450);

    let refunded = refund_order(&app.db, RefundOrderRequest {
        order_id: snap.order.id.clone(),
        lines: vec![RefundLineInput { item_id: coffee_line.id.clone(), refund_qty: 1 }],
        actor_id: staff_id.into(),
        idempotency_key: "refund-001".into(),
        reason: "Spilled extra cup".into(),
        refunded_at: t0 + Duration::minutes(12),
    }).await.unwrap();
    assert_eq!(refunded.order.status, "PARTIALLY_REFUNDED");
    assert_eq!(refunded.payments.last().unwrap().payment_method, "EFTPOS");
}
