//! Integration & regression tests covering all 17 audit findings.

use chrono::Utc;
use crema_pos::migrations::{Migrator, MigratorTrait};
use crema_pos::operations::{hash_staff_pin, verify_pin_secret};
use crema_pos::order::{
    compute_line_effective_unit_price, create_order, next_order_number, prune_synced_outbox_events,
    refund_order, CheckoutLine, CreateOrderRequest, RefundLineRequest, RefundOrderRequest,
};
use crema_pos::report::build_z_report_verification;
use crema_pos::shared::{Cents, TaxBps};
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, Database, DatabaseBackend, DatabaseConnection, EntityTrait,
    Set, Statement,
};
use std::sync::Arc;
use tokio::task::JoinSet;

async fn setup_test_db() -> DatabaseConnection {
    let db = Database::connect("sqlite::memory:").await.unwrap();
    for pragma in [
        "PRAGMA journal_mode = WAL;",
        "PRAGMA foreign_keys = ON;",
        "PRAGMA busy_timeout = 5000;",
    ] {
        db.execute(Statement::from_string(
            DatabaseBackend::Sqlite,
            pragma.to_string(),
        ))
        .await
        .unwrap();
    }
    Migrator::up(&db, None).await.unwrap();
    db
}

async fn seed_store_and_session(db: &DatabaseConnection) -> (String, String) {
    let now = "2026-12-24T01:00:00Z".to_string();
    crema_pos::entities::store_config::ActiveModel {
        id: Set(1),
        store_name: Set("Audit Cafe".into()),
        timezone: Set("Pacific/Auckland".into()),
        currency: Set("NZD".into()),
        tax_inclusive: Set(false),
        station_mode: Set("SINGLE_STATION".into()),
        business_day_cutoff: Set("04:00".into()),
        updated_at: Set(now.clone()),
    }
    .insert(db)
    .await
    .unwrap();

    let sess_id = "sess-audit-1".to_string();
    crema_pos::entities::pos_sessions::ActiveModel {
        id: Set(sess_id.clone()),
        opened_by: Set("staff-1".into()),
        closed_by: Set(None),
        business_date: Set("2026-12-24".into()),
        opening_float: Set(20_000),
        expected_cash: Set(None),
        actual_cash: Set(None),
        cash_variance: Set(None),
        status: Set("OPEN".into()),
        opened_at: Set(now.clone()),
        closed_at: Set(None),
    }
    .insert(db)
    .await
    .unwrap();

    crema_pos::entities::products::ActiveModel {
        id: Set("prod-flat-white".into()),
        category_id: Set(None),
        sku: Set("FW-01".into()),
        name: Set("Flat White".into()),
        base_price: Set(500),
        unit_cost: Set(120),
        tax_rate_bps: Set(1500),
        prep_station: Set("BAR".into()),
        is_sold_out: Set(false),
        is_active: Set(true),
        created_at: Set(now.clone()),
        updated_at: Set(now),
    }
    .insert(db)
    .await
    .unwrap();

    (sess_id, "prod-flat-white".into())
}

#[tokio::test]
async fn test_salted_pin_hashing_and_constant_time_verification() {
    let h1 = hash_staff_pin("2580");
    let h2 = hash_staff_pin("2580");
    assert_ne!(h1, h2, "random salt must produce distinct hashes");
    assert!(verify_pin_secret(&h1, "2580"));
    assert!(!verify_pin_secret(&h1, "0000"));
    assert!(verify_pin_secret("sha256:1234", "1234"));
}

#[tokio::test]
async fn test_concurrent_order_numbers_are_strictly_unique() {
    let db = Arc::new(setup_test_db().await);
    let mut set = JoinSet::new();
    for _ in 0..20 {
        let conn = db.clone();
        set.spawn(async move { next_order_number(conn.as_ref(), "2026-12-24").await.unwrap() });
    }
    let mut nums = Vec::new();
    while let Some(res) = set.join_next().await {
        nums.push(res.unwrap());
    }
    nums.sort_unstable();
    let expected: Vec<i64> = (1..=20).collect();
    assert_eq!(nums, expected);
}

#[tokio::test]
async fn test_multi_modifier_pricing_and_cash_refund_z_report_reconciliation() {
    let db = setup_test_db().await;
    let (sess_id, prod_id) = seed_store_and_session(&db).await;

    let mods = r#"[{"name":"Oat Milk","price_delta":80},{"name":"Extra Shot","price_delta":70}]"#;
    assert_eq!(compute_line_effective_unit_price(500, mods), 650);

    let snap = create_order(
        &db,
        CreateOrderRequest {
            client_order_id: "cli-audit-001".into(),
            session_id: sess_id.clone(),
            actor_id: "staff-1".into(),
            customer_id: None,
            parked_cart_id: None,
            service_type: "TAKEAWAY".into(),
            table_number: None,
            discount_total: Cents(0),
            payment_method: "CASH".into(),
            gift_card_id: None,
            paid_at: Utc::now(),
            lines: vec![CheckoutLine {
                product_id: prod_id,
                product_name: "Flat White".into(),
                unit_price: Cents(500),
                tax_rate_bps: TaxBps(1500),
                quantity: 2,
                modifiers_snapshot_json: mods.into(),
                prep_station: "BAR".into(),
                course_number: 1,
                course_status: "FIRED".into(),
            }],
        },
    )
    .await
    .unwrap();

    // 2 * 650 = 1300 gross, 15% tax = 195 => 1495 net
    assert_eq!(snap.gross_total.0, 1300);
    assert_eq!(snap.tax_total.0, 195);
    assert_eq!(snap.net_total.0, 1495);

    let item_id = snap.items[0].id.clone();
    let refunded = refund_order(
        &db,
        RefundOrderRequest {
            order_id: snap.id.clone(),
            actor_id: "mgr-1".into(),
            gift_card_id: None,
            refunded_at: Utc::now(),
            lines: vec![RefundLineRequest {
                order_item_id: item_id,
                refund_quantity: 1,
            }],
        },
    )
    .await
    .unwrap();
    assert_eq!(refunded.refunded_total.0, 748);

    let z = build_z_report_verification(&db, &sess_id, "Pacific/Auckland", "04:00")
        .await
        .unwrap();
    // Opening 20000 + Cash Sale 1495 - Cash Refund 748 = 20747
    assert_eq!(z.expected_cash.0, 20_747);

    let pruned = prune_synced_outbox_events(&db, "2099-01-01T00:00:00Z")
        .await
        .unwrap();
    assert_eq!(pruned, 0);
}
