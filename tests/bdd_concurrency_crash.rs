mod common;

use chrono::{TimeZone, Utc};
use common::harness::PosTestApp;
use crema_pos::catalog::{consume_daily_stock_atomic, upsert_product, UpsertProductRequest};
use crema_pos::entities::{pos_terminals, staff_users, store_settings};
use crema_pos::order::{upsert_parked_cart, ParkCartRequest};
use crema_pos::session::{open_session, OpenSessionRequest};
use crema_pos::shared::{Cents, TaxBps};
use futures::future::join_all;
use sea_orm::{ActiveModelTrait, Set};
use uuid::Uuid;

// Requirement traceability markers:
// REQ-SYS-05 REQ-SYS-06

async fn seed_concurrency_env(
    app: &PosTestApp,
    ts: chrono::DateTime<Utc>,
) -> (String, String) {
    let now = ts.to_rfc3339();
    let term_id = Uuid::now_v7().to_string();
    let staff_id = Uuid::now_v7().to_string();

    store_settings::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        store_name: Set("CremaPOS Concurrency".into()),
        timezone: Set("Pacific/Auckland".into()),
        business_day_cutoff_time: Set("03:00".into()),
        tax_mode: Set("INCLUSIVE".into()),
        default_tax_rate_bps: Set(1500),
        cash_rounding_cents: Set(10),
        deployment_mode: Set("MULTI_STATION".into()),
        updated_at: Set(now.clone()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    pos_terminals::ActiveModel {
        id: Set(term_id.clone()),
        name: Set("POS 1".into()),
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
        role: Set("MANAGER".into()),
        hourly_rate_cents: Set(3000),
        archived_at: Set(None),
        created_at: Set(now),
    }
    .insert(&app.db)
    .await
    .unwrap();

    let sess = open_session(&app.db, OpenSessionRequest {
        terminal_id: term_id,
        cashier_id: staff_id,
        opening_cash_cents: Cents::new(20_000),
        checklist_snapshot_json: "{}".into(),
        opened_at: ts,
    }).await.unwrap();

    let limited = upsert_product(&app.db, UpsertProductRequest {
        id: None,
        name: "Limited Cinnamon Bun".into(),
        product_type: "SINGLE".into(),
        base_price: Cents::new(650),
        estimated_cost: Cents::new(200),
        tax_rate: TaxBps::new(1500),
        prep_station: "CABINET".into(),
        daily_stock_remaining: Some(3),
        barcode: None,
        recipe_guide_markdown: None,
    }).await.unwrap();

    (sess.id, limited.id)
}

#[tokio::test]
async fn req_sys_05_to_06_concurrent_stock_oversell_and_parked_cart_race() {
    let app = PosTestApp::new().await;
    let ts = Utc.with_ymd_and_hms(2026, 12, 23, 1, 0, 0).unwrap();
    let (session_id, product_id) = seed_concurrency_env(&app, ts).await;

    // 1. 10 concurrent buyers contend for 3 remaining cinnamon buns -> exactly 3 succeed, 7 rejected
    let stock_futs = (0..10).map(|_| consume_daily_stock_atomic(&app.db, &product_id, 1));
    let stock_results = join_all(stock_futs).await;
    let ok_stock = stock_results.iter().filter(|r| r.is_ok()).count();
    let err_stock = stock_results.iter().filter(|r| r.is_err()).count();
    assert_eq!(ok_stock, 3);
    assert_eq!(err_stock, 7);

    // 2. 6 concurrent terminals edit the same parked cart version 1 -> exactly 1 wins (v2), 5 conflict
    let cart = upsert_parked_cart(&app.db, ParkCartRequest {
        id: None,
        session_id: session_id.clone(),
        label: "Table 9".into(),
        items_json: "[]".into(),
        expected_version: 0,
        updated_at: ts,
    }).await.unwrap();

    let cart_futs = (0..6).map(|idx| {
        upsert_parked_cart(&app.db, ParkCartRequest {
            id: Some(cart.id.clone()),
            session_id: session_id.clone(),
            label: format!("Table 9 Terminal {idx}"),
            items_json: "[]".into(),
            expected_version: 1,
            updated_at: ts,
        })
    });
    let cart_results = join_all(cart_futs).await;
    assert_eq!(cart_results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(cart_results.iter().filter(|r| r.is_err()).count(), 5);

    app.assert_system_invariants().await;
}
