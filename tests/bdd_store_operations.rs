mod common;

use chrono::{DateTime, TimeZone, Utc};
use common::harness::PosTestApp;
use crema_pos::{
    entities::{
        audit_logs, orders, parked_carts, pos_terminals, staff_time_entries, staff_users,
        store_settings,
    },
    session::{
        close_session, open_session, record_drawer_movement, CloseSessionRequest,
        DrawerMovementType, OpenSessionRequest, SessionError,
    },
    shared::Cents,
};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use uuid::Uuid;

// Requirement traceability markers:
// REQ-OPS-01 REQ-OPS-02 REQ-OPS-03 REQ-OPS-04 REQ-OPS-05

async fn seed_store_and_staff(app: &PosTestApp) -> (String, String, String) {
    let now = "2026-12-23T00:00:00Z".to_string();
    let terminal_id = Uuid::now_v7().to_string();
    let manager_id = Uuid::now_v7().to_string();
    let barista_id = Uuid::now_v7().to_string();

    store_settings::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        store_name: Set("CremaPOS Auckland".into()),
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
        id: Set(terminal_id.clone()),
        name: Set("Main POS".into()),
        default_station: Set("BAR".into()),
        printer_device_uri: Set(None),
        drawer_port_uri: Set(None),
        created_at: Set(now.clone()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    for (id, name, role) in [(&manager_id, "Rui", "MANAGER"), (&barista_id, "Alex", "BARISTA")] {
        staff_users::ActiveModel {
            id: Set(id.clone()),
            name: Set(name.into()),
            pin_hash: Set("pin_hash".into()),
            role: Set(role.into()),
            hourly_rate_cents: Set(3000),
            archived_at: Set(None),
            created_at: Set(now.clone()),
        }
        .insert(&app.db)
        .await
        .unwrap();
    }
    (terminal_id, manager_id, barista_id)
}

async fn seed_blocking_shift_artifacts(
    app: &PosTestApp,
    session_id: &str,
    terminal_id: &str,
    barista_id: &str,
    business_date: &str,
    ts: DateTime<Utc>,
) -> (String, String, String) {
    let order_id = Uuid::now_v7().to_string();
    orders::ActiveModel {
        id: Set(order_id.clone()),
        client_order_id: Set("client-ord-in-progress".into()),
        order_no: Set(1),
        service_type: Set("TAKEAWAY".into()),
        table_number: Set(None),
        session_id: Set(session_id.into()),
        actor_id: Set(barista_id.into()),
        customer_id: Set(None),
        business_date: Set(business_date.into()),
        order_status: Set("PAID".into()),
        fulfillment_status: Set("IN_PROGRESS".into()),
        gross_amount_cents: Set(550),
        discount_amount_cents: Set(0),
        adjustment_amount_cents: Set(0),
        refunded_amount_cents: Set(0),
        net_amount_cents: Set(550),
        tax_amount_cents: Set(72),
        tip_amount_cents: Set(0),
        paid_at: Set(ts.to_rfc3339()),
        brewing_started_at: Set(None),
        ready_at: Set(None),
        version: Set(1),
    }
    .insert(&app.db)
    .await
    .unwrap();

    let (cart_id, entry_id) = seed_cart_and_time_entry(app, terminal_id, barista_id, business_date, ts).await;
    (order_id, cart_id, entry_id)
}

async fn seed_cart_and_time_entry(
    app: &PosTestApp,
    terminal_id: &str,
    barista_id: &str,
    business_date: &str,
    ts: DateTime<Utc>,
) -> (String, String) {
    let cart_id = Uuid::now_v7().to_string();
    parked_carts::ActiveModel {
        id: Set(cart_id.clone()),
        cart_tag: Set("Window Table".into()),
        terminal_id: Set(terminal_id.into()),
        customer_id: Set(None),
        items_snapshot_json: Set("[]".into()),
        status: Set("ACTIVE".into()),
        version: Set(1),
        expires_at: Set("2026-12-23T02:00:00Z".into()),
        updated_at: Set(ts.to_rfc3339()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    let entry_id = Uuid::now_v7().to_string();
    staff_time_entries::ActiveModel {
        id: Set(entry_id.clone()),
        staff_id: Set(barista_id.into()),
        business_date: Set(business_date.into()),
        clock_in_at: Set(ts.to_rfc3339()),
        clock_out_at: Set(None),
        break_minutes: Set(0),
        auto_closed: Set(false),
    }
    .insert(&app.db)
    .await
    .unwrap();
    (cart_id, entry_id)
}

#[tokio::test]
async fn req_ops_05_session_cutoff_date_locking_and_pre_close_guards() {
    let app = PosTestApp::new().await;
    let (terminal_id, manager_id, barista_id) = seed_store_and_staff(&app).await;
    let ts = Utc.with_ymd_and_hms(2026, 12, 22, 12, 30, 0).unwrap();

    let session = open_session(&app.db, OpenSessionRequest {
        terminal_id: terminal_id.clone(),
        cashier_id: barista_id.clone(),
        opening_cash_cents: Cents::new(30_000),
        checklist_snapshot_json: "{}".into(),
        opened_at: ts,
    }).await.unwrap();
    assert_eq!(session.business_date, "2026-12-22");

    record_drawer_movement(&app.db, &session.id, &barista_id, DrawerMovementType::PettyExpense, Cents::new(2500), "Milk", ts).await.unwrap();
    let (order_id, cart_id, entry_id) = seed_blocking_shift_artifacts(&app, &session.id, &terminal_id, &barista_id, &session.business_date, ts).await;

    let close_time = Utc.with_ymd_and_hms(2026, 12, 22, 13, 30, 0).unwrap();
    let blocked = close_session(&app.db, CloseSessionRequest {
        session_id: session.id.clone(),
        actor_id: barista_id.clone(),
        approver_id: Some(manager_id.clone()),
        counted_cash_cents: Cents::new(27_500),
        closed_at: close_time,
    }).await;
    assert!(matches!(blocked, Err(SessionError::InProgressOrdersBlockClose { .. })));

    let ord_model = orders::Entity::find_by_id(order_id).one(&app.db).await.unwrap().unwrap();
    let mut ord_active: orders::ActiveModel = ord_model.into();
    ord_active.fulfillment_status = Set("COMPLETED".into());
    ord_active.update(&app.db).await.unwrap();

    let summary = close_session(&app.db, CloseSessionRequest {
        session_id: session.id,
        actor_id: barista_id,
        approver_id: Some(manager_id),
        counted_cash_cents: Cents::new(27_400),
        closed_at: close_time,
    }).await.unwrap();

    assert_eq!(summary.session.variance_cents, Some(-100));
    assert_eq!(parked_carts::Entity::find_by_id(cart_id).one(&app.db).await.unwrap().unwrap().status, "ABANDONED");
    assert!(staff_time_entries::Entity::find_by_id(entry_id).one(&app.db).await.unwrap().unwrap().auto_closed);
    assert_eq!(audit_logs::Entity::find().all(&app.db).await.unwrap().len(), 3);
    app.assert_system_invariants().await;
}
