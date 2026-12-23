mod common;

use chrono::{Duration, TimeZone, Utc};
use common::harness::PosTestApp;
use crema_pos::entities::{pos_terminals, products, staff_users, store_settings};
use crema_pos::order::{create_order, CheckoutLineInput, CheckoutPaymentInput, CreateOrderRequest};
use crema_pos::session::{
    close_session, open_session, record_drawer_movement, CloseSessionRequest,
    DrawerMovementType, OpenSessionRequest, SessionError,
};
use crema_pos::shared::{Cents, TaxBps};
use sea_orm::{ActiveModelTrait, Set};
use uuid::Uuid;

// Requirement traceability markers:
// REQ-STR-01 REQ-STR-02 REQ-STR-03 REQ-STR-04

async fn seed_store(app: &PosTestApp, now_iso: &str) -> (String, String, String) {
    let term_id = Uuid::now_v7().to_string();
    let staff_id = Uuid::now_v7().to_string();
    let prod_id = Uuid::now_v7().to_string();

    store_settings::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        store_name: Set("CremaPOS Auckland".into()),
        timezone: Set("Pacific/Auckland".into()),
        business_day_cutoff_time: Set("03:00".into()),
        tax_mode: Set("INCLUSIVE".into()),
        default_tax_rate_bps: Set(1500),
        cash_rounding_cents: Set(10),
        deployment_mode: Set("SINGLE_STATION".into()),
        updated_at: Set(now_iso.to_string()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    pos_terminals::ActiveModel {
        id: Set(term_id.clone()),
        name: Set("Front Counter 1".into()),
        default_station: Set("BAR".into()),
        printer_device_uri: Set(None),
        drawer_port_uri: Set(None),
        created_at: Set(now_iso.to_string()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    staff_users::ActiveModel {
        id: Set(staff_id.clone()),
        name: Set("Alex".into()),
        pin_hash: Set("hash".into()),
        role: Set("MANAGER".into()),
        hourly_rate_cents: Set(3000),
        archived_at: Set(None),
        created_at: Set(now_iso.to_string()),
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
        created_at: Set(now_iso.to_string()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    (term_id, staff_id, prod_id)
}

#[tokio::test]
async fn req_str_01_to_04_session_lifecycle_and_closing_gate() {
    let app = PosTestApp::new().await;
    // 2026-12-20 13:30 UTC == 2026-12-21 02:30 NZDT (< 03:00 cutoff -> business_date 2026-12-20)
    let open_ts = Utc.with_ymd_and_hms(2026, 12, 20, 13, 30, 0).unwrap();
    let (term_id, staff_id, prod_id) = seed_store(&app, &open_ts.to_rfc3339()).await;

    let session = open_session(&app.db, OpenSessionRequest {
        terminal_id: term_id.clone(),
        cashier_id: staff_id.clone(),
        opening_cash_cents: Cents::new(20_000),
        checklist_snapshot_json: r#"{"espresso_dialed":true}"#.into(),
        opened_at: open_ts,
    }).await.unwrap();
    assert_eq!(session.business_date, "2026-12-20");

    let dup = open_session(&app.db, OpenSessionRequest {
        terminal_id: term_id,
        cashier_id: staff_id.clone(),
        opening_cash_cents: Cents::new(10_000),
        checklist_snapshot_json: "{}".into(),
        opened_at: open_ts + Duration::minutes(5),
    }).await;
    assert!(matches!(dup, Err(SessionError::SessionAlreadyOpen(_))));

    verify_drawer_and_closing_gate(&app, &session.id, &staff_id, &prod_id, open_ts).await;
    app.assert_system_invariants().await;
}

async fn verify_drawer_and_closing_gate(
    app: &PosTestApp,
    session_id: &str,
    staff_id: &str,
    prod_id: &str,
    open_ts: chrono::DateTime<Utc>,
) {
    record_drawer_movement(&app.db, session_id, staff_id, DrawerMovementType::PayOut, Cents::new(2_500), "Emergency milk", open_ts + Duration::minutes(10)).await.unwrap();

    let order_snap = create_order(&app.db, CreateOrderRequest {
        client_order_id: "client-ord-1".into(),
        session_id: session_id.into(),
        actor_id: staff_id.into(),
        customer_id: None,
        service_type: "TAKEAWAY".into(),
        table_number: None,
        discount: Cents::ZERO,
        lines: vec![CheckoutLineInput {
            product_id: prod_id.into(),
            product_name: "Flat White".into(),
            prep_station: "BAR".into(),
            dining_option: "TAKEAWAY".into(),
            unit_price: Cents::new(550),
            estimated_cost: Cents::new(135),
            tax_rate: TaxBps::new(1500),
            quantity: 1,
            modifiers_json: "[]".into(),
            signature: "flat-white:std".into(),
        }],
        payments: vec![CheckoutPaymentInput { method: "CASH".into(), amount: Cents::new(550), tip: Cents::ZERO, external_ref_no: None }],
        paid_at: open_ts + Duration::minutes(15),
    }).await.unwrap();

    let blocked = close_session(&app.db, CloseSessionRequest {
        session_id: session_id.into(),
        actor_id: staff_id.into(),
        approver_id: None,
        counted_cash_cents: Cents::new(18_000),
        closed_at: open_ts + Duration::hours(4),
    }).await;
    assert!(matches!(blocked, Err(SessionError::InProgressOrdersBlockClose { .. })));

    let mut active_ord: crema_pos::entities::orders::ActiveModel = order_snap.order.into();
    active_ord.fulfillment_status = Set("COMPLETED".into());
    active_ord.update(&app.db).await.unwrap();

    let closed = close_session(&app.db, CloseSessionRequest {
        session_id: session_id.into(),
        actor_id: staff_id.into(),
        approver_id: None,
        counted_cash_cents: Cents::new(18_000),
        closed_at: open_ts + Duration::hours(4),
    }).await.unwrap();
    assert_eq!(closed.expected_cash, Cents::new(18_050));
    assert_eq!(closed.cash_variance, Cents::new(-50));
}
