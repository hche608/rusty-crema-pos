mod common;

use axum::http::StatusCode;
use chrono::{DateTime, Duration, TimeZone, Utc};
use common::harness::PosTestApp;
use crema_pos::{
    entities::{order_items, pos_terminals, products, staff_users, store_settings},
    order::{
        create_order, edit_order_before_completion, refund_order, upsert_parked_cart,
        CheckoutLineInput, CheckoutPaymentInput, CreateOrderRequest, OrderEditRequest, OrderError,
        ParkCartRequest, RefundOrderRequest,
    },
    session::{open_session, OpenSessionRequest},
    shared::{Cents, TaxBps},
};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use uuid::Uuid;

// Requirement traceability markers:
// REQ-POS-01 REQ-POS-02 REQ-POS-03 REQ-POS-04 REQ-POS-05 REQ-POS-06 REQ-POS-07

async fn seed_checkout_env(app: &PosTestApp, ts: DateTime<Utc>) -> (String, String, String) {
    let now = ts.to_rfc3339();
    let term_id = Uuid::now_v7().to_string();
    let staff_id = Uuid::now_v7().to_string();
    let prod_id = Uuid::now_v7().to_string();

    store_settings::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        store_name: Set("CremaPOS".into()),
        timezone: Set("Pacific/Auckland".into()),
        business_day_cutoff_time: Set("03:00".into()),
        tax_mode: Set("INCLUSIVE".into()),
        default_tax_rate_bps: Set(1500),
        cash_rounding_cents: Set(10),
        deployment_mode: Set("SINGLE_STATION".into()),
        updated_at: Set(now.clone()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    pos_terminals::ActiveModel {
        id: Set(term_id.clone()),
        name: Set("Counter 1".into()),
        default_station: Set("BAR".into()),
        printer_device_uri: Set(None),
        drawer_port_uri: Set(None),
        created_at: Set(now.clone()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    staff_users::ActiveModel {
        id: Set(staff_id.clone()),
        name: Set("Alex".into()),
        pin_hash: Set("hash".into()),
        role: Set("BARISTA".into()),
        hourly_rate_cents: Set(2800),
        archived_at: Set(None),
        created_at: Set(now.clone()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    products::ActiveModel {
        id: Set(prod_id.clone()),
        name: Set("Flat White".into()),
        product_type: Set("SINGLE".into()),
        base_price_cents: Set(550),
        estimated_cost_cents: Set(135),
        tax_rate_bps: Set(1500),
        prep_station: Set("BAR".into()),
        daily_stock_remaining: Set(None),
        barcode: Set(None),
        recipe_guide_markdown: Set(None),
        is_sold_out: Set(false),
        archived_at: Set(None),
        created_at: Set(now),
    }
    .insert(&app.db)
    .await
    .unwrap();

    let session = open_session(&app.db, OpenSessionRequest {
        terminal_id: term_id.clone(),
        cashier_id: staff_id.clone(),
        opening_cash_cents: Cents::new(20_000),
        checklist_snapshot_json: "{}".into(),
        opened_at: ts,
    })
    .await
    .unwrap();

    (term_id, staff_id, format!("{}:{prod_id}", session.id))
}

#[tokio::test]
async fn req_pos_01_to_07_park_checkout_idempotency_edit_and_refund_priority() {
    let app = PosTestApp::new().await;
    assert_eq!(app.get_health().await, StatusCode::OK);
    let ts = Utc.with_ymd_and_hms(2026, 12, 23, 0, 0, 0).unwrap();
    let (term_id, staff_id, sess_prod) = seed_checkout_env(&app, ts).await;
    let (session_id, prod_id) = sess_prod.split_once(':').unwrap();

    // 1. Optimistic locking on parked_carts
    let cart = upsert_parked_cart(&app.db, ParkCartRequest {
        cart_id: None,
        expected_version: None,
        cart_tag: "Table 3".into(),
        terminal_id: term_id.clone(),
        customer_id: None,
        items_snapshot_json: "[1]".into(),
        expires_at: ts + Duration::hours(2),
        now: ts,
    }).await.unwrap();
    assert_eq!(cart.version, 1);

    let stale = upsert_parked_cart(&app.db, ParkCartRequest {
        cart_id: Some(cart.id),
        expected_version: Some(0),
        cart_tag: "Table 3".into(),
        terminal_id: term_id,
        customer_id: None,
        items_snapshot_json: "[2]".into(),
        expires_at: ts + Duration::hours(2),
        now: ts,
    }).await;
    assert!(matches!(stale, Err(OrderError::ParkedCartVersionConflict(_))));

    // 2. Idempotent split-tender checkout (GIFT_CARD 400 + EFTPOS 400 + CASH 300 = 1100 cents)
    let req = CreateOrderRequest {
        client_order_id: "pos-idem-001".into(),
        session_id: session_id.to_string(),
        actor_id: staff_id.clone(),
        customer_id: None,
        service_type: "TAKEAWAY".into(),
        table_number: None,
        discount: Cents::new(0),
        lines: vec![CheckoutLineInput {
            product_id: prod_id.to_string(),
            product_name: "Flat White".into(),
            prep_station: "BAR".into(),
            dining_option: "TAKEAWAY".into(),
            unit_price: Cents::new(550),
            estimated_cost: Cents::new(135),
            tax_rate: TaxBps::new(1500),
            quantity: 2,
            modifiers_json: "[]".into(),
            signature: "fw:std".into(),
        }],
        payments: vec![
            CheckoutPaymentInput { method: "CASH".into(), amount: Cents::new(300), tip: Cents::ZERO, external_ref_no: None },
            CheckoutPaymentInput { method: "GIFT_CARD".into(), amount: Cents::new(400), tip: Cents::ZERO, external_ref_no: None },
            CheckoutPaymentInput { method: "EFTPOS".into(), amount: Cents::new(400), tip: Cents::new(100), external_ref_no: Some("EFT-1".into()) },
        ],
        paid_at: ts,
    };
    let snap1 = create_order(&app.db, req.clone()).await.unwrap();
    let snap2 = create_order(&app.db, req).await.unwrap();
    assert_eq!(snap1.order.id, snap2.order.id);

    // 3. Pre-completion OrderEdit surcharge (+100 cents), then reject after preparation
    let item_id = snap1.items[0].id.clone();
    let edited = edit_order_before_completion(&app.db, OrderEditRequest {
        idempotency_key: "edit-001".into(),
        order_id: snap1.order.id.clone(),
        item_id: item_id.clone(),
        actor_id: staff_id.clone(),
        surcharge: Cents::new(100),
        updated_modifiers_json: r#"["Oat"]"#.into(),
        payment_method: "EFTPOS".into(),
        edited_at: ts,
    }).await.unwrap();
    assert_eq!(edited.order.net_amount_cents, 1200);

    // 4. Partial refund of 600 cents -> drains GIFT_CARD (400) first, then EFTPOS (200), keeping CASH (300) intact
    let refunded = refund_order(&app.db, RefundOrderRequest {
        idempotency_key: "ref-001".into(),
        order_id: snap1.order.id.clone(),
        actor_id: staff_id.clone(),
        refund_amount: Cents::new(600),
        reason: "Cancelled 1 cup".into(),
        refunded_at: ts,
    }).await.unwrap();
    let neg_payments: Vec<_> = refunded.payments.iter().filter(|p| p.amount_cents < 0).collect();
    assert_eq!(neg_payments.len(), 2);
    assert!(neg_payments.iter().any(|p| p.payment_method == "GIFT_CARD" && p.amount_cents == -400));
    assert!(neg_payments.iter().any(|p| p.payment_method == "EFTPOS" && p.amount_cents == -200));

    // Mark prepared -> subsequent OrderEdit must fail
    let item_model = order_items::Entity::find_by_id(item_id.clone()).one(&app.db).await.unwrap().unwrap();
    let mut item_active: order_items::ActiveModel = item_model.into();
    item_active.prepared_quantity = Set(1);
    item_active.update(&app.db).await.unwrap();
    let post_prep = edit_order_before_completion(&app.db, OrderEditRequest {
        idempotency_key: "edit-002".into(),
        order_id: snap1.order.id,
        item_id,
        actor_id: staff_id,
        surcharge: Cents::new(50),
        updated_modifiers_json: "[]".into(),
        payment_method: "CASH".into(),
        edited_at: ts,
    }).await;
    assert!(matches!(post_prep, Err(OrderError::OrderEditAfterPreparation(_))));

    app.assert_system_invariants().await;
}
