mod common;

use chrono::{TimeZone, Utc};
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
        store_name: Set("CremaPOS Auckland".to_string()),
        timezone: Set("Pacific/Auckland".to_string()),
        business_day_cutoff_time: Set("03:00".to_string()),
        tax_mode: Set("INCLUSIVE".to_string()),
        default_tax_rate_bps: Set(1500),
        cash_rounding_cents: Set(10),
        deployment_mode: Set("SINGLE_STATION".to_string()),
        updated_at: Set(now.clone()),
    }
    .insert(&app.db)
    .await
    .unwrap_or_else(|_| unreachable!());

    pos_terminals::ActiveModel {
        id: Set(terminal_id.clone()),
        name: Set("Main POS".to_string()),
        default_station: Set("BAR".to_string()),
        printer_device_uri: Set(None),
        drawer_port_uri: Set(None),
        created_at: Set(now.clone()),
    }
    .insert(&app.db)
    .await
    .unwrap_or_else(|_| unreachable!());

    for (id, name, role) in [
        (&manager_id, "Rui", "MANAGER"),
        (&barista_id, "Alex", "BARISTA"),
    ] {
        staff_users::ActiveModel {
            id: Set(id.clone()),
            name: Set(name.to_string()),
            pin_hash: Set("pin_hash".to_string()),
            role: Set(role.to_string()),
            hourly_rate_cents: Set(3000),
            archived_at: Set(None),
            created_at: Set(now.clone()),
        }
        .insert(&app.db)
        .await
        .unwrap_or_else(|_| unreachable!());
    }

    (terminal_id, manager_id, barista_id)
}

#[tokio::test]
async fn req_ops_05_session_cutoff_date_locking_and_pre_close_guards() {
    let app = PosTestApp::new().await;
    let (terminal_id, manager_id, barista_id) = seed_store_and_staff(&app).await;

    // 2026-12-23 01:30 NZDT (UTC+13) == 2026-12-22 12:30 UTC -> strictly before 03:00 cutoff,
    // so business_date must lock to 2026-12-22.
    let late_night_utc = Utc.with_ymd_and_hms(2026, 12, 22, 12, 30, 0).unwrap();
    let session = open_session(
        &app.db,
        OpenSessionRequest {
            terminal_id: terminal_id.clone(),
            cashier_id: barista_id.clone(),
            opening_cash_cents: Cents::new(30_000),
            checklist_snapshot_json: r#"{"grinder_calibrated":true}"#.to_string(),
            opened_at: late_night_utc,
        },
    )
    .await
    .unwrap_or_else(|_| unreachable!());

    assert_eq!(session.business_date, "2026-12-22");
    assert_eq!(session.status, "OPEN");

    // Duplicate open session on same terminal must be rejected
    let dup_res = open_session(
        &app.db,
        OpenSessionRequest {
            terminal_id: terminal_id.clone(),
            cashier_id: manager_id.clone(),
            opening_cash_cents: Cents::new(20_000),
            checklist_snapshot_json: "{}".to_string(),
            opened_at: late_night_utc,
        },
    )
    .await;
    assert!(matches!(dup_res, Err(SessionError::SessionAlreadyOpen(_))));

    // Record petty cash expense (-$25.00 = -2500 cents -> expected_cash_cents becomes 27_500)
    record_drawer_movement(
        &app.db,
        &session.id,
        &barista_id,
        DrawerMovementType::PettyExpense,
        Cents::new(2500),
        "Emergency oat milk purchase",
        late_night_utc,
    )
    .await
    .unwrap_or_else(|_| unreachable!());

    // Insert an IN_PROGRESS order, an ACTIVE parked_cart, and an open staff_time_entry
    let order_id = Uuid::now_v7().to_string();
    orders::ActiveModel {
        id: Set(order_id.clone()),
        client_order_id: Set("client-ord-in-progress".to_string()),
        order_no: Set(1),
        service_type: Set("TAKEAWAY".to_string()),
        table_number: Set(None),
        session_id: Set(session.id.clone()),
        actor_id: Set(barista_id.clone()),
        customer_id: Set(None),
        business_date: Set(session.business_date.clone()),
        order_status: Set("PAID".to_string()),
        fulfillment_status: Set("IN_PROGRESS".to_string()),
        gross_amount_cents: Set(550),
        discount_amount_cents: Set(0),
        adjustment_amount_cents: Set(0),
        refunded_amount_cents: Set(0),
        net_amount_cents: Set(550),
        tax_amount_cents: Set(72),
        tip_amount_cents: Set(0),
        paid_at: Set(late_night_utc.to_rfc3339()),
        brewing_started_at: Set(None),
        ready_at: Set(None),
        version: Set(1),
    }
    .insert(&app.db)
    .await
    .unwrap_or_else(|_| unreachable!());

    let cart_id = Uuid::now_v7().to_string();
    parked_carts::ActiveModel {
        id: Set(cart_id.clone()),
        cart_tag: Set("Window Table".to_string()),
        terminal_id: Set(terminal_id.clone()),
        customer_id: Set(None),
        items_snapshot_json: Set("[]".to_string()),
        status: Set("ACTIVE".to_string()),
        version: Set(1),
        expires_at: Set("2026-12-23T02:00:00Z".to_string()),
        updated_at: Set(late_night_utc.to_rfc3339()),
    }
    .insert(&app.db)
    .await
    .unwrap_or_else(|_| unreachable!());

    let time_entry_id = Uuid::now_v7().to_string();
    staff_time_entries::ActiveModel {
        id: Set(time_entry_id.clone()),
        staff_id: Set(barista_id.clone()),
        business_date: Set(session.business_date.clone()),
        clock_in_at: Set(late_night_utc.to_rfc3339()),
        clock_out_at: Set(None),
        break_minutes: Set(0),
        auto_closed: Set(false),
    }
    .insert(&app.db)
    .await
    .unwrap_or_else(|_| unreachable!());

    // Pre-close Guard 1: Closing session while order is IN_PROGRESS must fail
    let close_time = Utc.with_ymd_and_hms(2026, 12, 22, 13, 30, 0).unwrap();
    let blocked = close_session(
        &app.db,
        CloseSessionRequest {
            session_id: session.id.clone(),
            actor_id: barista_id.clone(),
            approver_id: Some(manager_id.clone()),
            counted_cash_cents: Cents::new(27_500),
            closed_at: close_time,
        },
    )
    .await;
    assert!(matches!(
        blocked,
        Err(SessionError::InProgressOrdersBlockClose {
            in_progress_count: 1,
            ..
        })
    ));

    // Complete the order in KDS, then close session
    let ord_model = orders::Entity::find_by_id(order_id)
        .one(&app.db)
        .await
        .unwrap_or_else(|_| unreachable!())
        .unwrap_or_else(|| unreachable!());
    let mut ord_active: orders::ActiveModel = ord_model.into();
    ord_active.fulfillment_status = Set("COMPLETED".to_string());
    ord_active
        .update(&app.db)
        .await
        .unwrap_or_else(|_| unreachable!());

    let summary = close_session(
        &app.db,
        CloseSessionRequest {
            session_id: session.id.clone(),
            actor_id: barista_id.clone(),
            approver_id: Some(manager_id.clone()),
            counted_cash_cents: Cents::new(27_400), // -$1.00 variance
            closed_at: close_time,
        },
    )
    .await
    .unwrap_or_else(|_| unreachable!());

    assert_eq!(summary.session.status, "CLOSED");
    assert_eq!(summary.session.expected_cash_cents, 27_500);
    assert_eq!(summary.session.counted_cash_cents, Some(27_400));
    assert_eq!(summary.session.variance_cents, Some(-100));
    assert_eq!(summary.abandoned_carts_cleaned, 1);
    assert_eq!(summary.auto_closed_time_entries, 1);

    // Verify parked cart was transitioned to ABANDONED
    let closed_cart = parked_carts::Entity::find_by_id(cart_id)
        .one(&app.db)
        .await
        .unwrap_or_else(|_| unreachable!())
        .unwrap_or_else(|| unreachable!());
    assert_eq!(closed_cart.status, "ABANDONED");

    // Verify open time entry was auto-closed
    let closed_entry = staff_time_entries::Entity::find_by_id(time_entry_id)
        .one(&app.db)
        .await
        .unwrap_or_else(|_| unreachable!())
        .unwrap_or_else(|| unreachable!());
    assert!(closed_entry.auto_closed);
    assert!(closed_entry.clock_out_at.is_some());

    // Verify audit_logs captured SESSION_OPENED, CASH_DRAWER_MOVEMENT, and SESSION_CLOSED
    let logs = audit_logs::Entity::find()
        .all(&app.db)
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(logs.len(), 3);

    app.assert_system_invariants().await;
}
