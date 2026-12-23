mod common;

use chrono::{TimeZone, Utc};
use common::harness::PosTestApp;
use crema_pos::{
    entities::{pos_terminals, products, staff_users, store_settings},
    order::{create_order, CheckoutLineInput, CheckoutPaymentInput, CreateOrderRequest},
    report::{
        build_hourly_sales_buckets, build_menu_engineering_matrix, generate_z_report, MenuQuadrant,
    },
    session::{open_session, OpenSessionRequest},
    shared::{Cents, TaxBps},
};
use sea_orm::{ActiveModelTrait, Set};
use uuid::Uuid;

// Requirement traceability markers:
// REQ-RPT-01 REQ-RPT-02 REQ-RPT-03 REQ-RPT-04

#[tokio::test]
async fn req_rpt_01_to_04_hourly_buckets_menu_quadrants_and_z_report() {
    let app = PosTestApp::new().await;
    let ts = Utc.with_ymd_and_hms(2026, 12, 22, 20, 15, 0).unwrap();
    let (session_id, staff_id, star_id, dog_id) = seed_report_store(&app, ts).await;
    seed_sample_orders(&app, &session_id, &staff_id, &star_id, &dog_id, ts).await;

    let buckets = build_hourly_sales_buckets(&app.db, "2026-12-23", "Pacific/Auckland").await.unwrap();
    assert_eq!(buckets.len(), 1);
    assert_eq!(buckets[0].local_hour, 9);
    assert_eq!(buckets[0].net_sales, Cents::new(2400));

    let matrix = build_menu_engineering_matrix(&app.db, "2026-12-23").await.unwrap();
    assert_eq!(matrix[0].quadrant, MenuQuadrant::Star);
    assert_eq!(matrix[1].quadrant, MenuQuadrant::Dog);

    let z = generate_z_report(&app.db, "2026-12-23").await.unwrap();
    assert_eq!(z.gross_sales, Cents::new(2600));
    assert_eq!(z.discount_total, Cents::new(200));
    assert_eq!(z.net_sales, Cents::new(2400));
    assert_eq!(z.tips_collected, Cents::new(150));
    assert_eq!(z.tender_breakdown["EFTPOS"], Cents::new(2000));
    assert_eq!(z.tender_breakdown["CASH"], Cents::new(400));
    app.assert_system_invariants().await;
}

async fn seed_sample_orders(
    app: &PosTestApp,
    session_id: &str,
    staff_id: &str,
    star_id: &str,
    dog_id: &str,
    ts: chrono::DateTime<Utc>,
) {
    create_order(&app.db, CreateOrderRequest {
        client_order_id: "rpt-ord-001".into(),
        session_id: session_id.into(),
        actor_id: staff_id.into(),
        customer_id: None,
        service_type: "TAKEAWAY".into(),
        table_number: None,
        discount: Cents::new(200),
        lines: vec![CheckoutLineInput {
            product_id: star_id.into(),
            product_name: "Flat White".into(),
            prep_station: "BAR".into(),
            dining_option: "TAKEAWAY".into(),
            unit_price: Cents::new(550),
            estimated_cost: Cents::new(135),
            tax_rate: TaxBps::new(1500),
            quantity: 4,
            modifiers_json: "[]".into(),
            signature: "fw:std".into(),
        }],
        payments: vec![CheckoutPaymentInput {
            method: "EFTPOS".into(),
            amount: Cents::new(2000),
            tip: Cents::new(150),
            external_ref_no: None,
        }],
        paid_at: ts,
    }).await.unwrap();

    create_order(&app.db, CreateOrderRequest {
        client_order_id: "rpt-ord-002".into(),
        session_id: session_id.into(),
        actor_id: staff_id.into(),
        customer_id: None,
        service_type: "DINE_IN".into(),
        table_number: Some("T2".into()),
        discount: Cents::ZERO,
        lines: vec![CheckoutLineInput {
            product_id: dog_id.into(),
            product_name: "Fruit Toast".into(),
            prep_station: "KITCHEN".into(),
            dining_option: "DINE_IN".into(),
            unit_price: Cents::new(400),
            estimated_cost: Cents::new(250),
            tax_rate: TaxBps::new(1500),
            quantity: 1,
            modifiers_json: "[]".into(),
            signature: "ft:std".into(),
        }],
        payments: vec![CheckoutPaymentInput {
            method: "CASH".into(),
            amount: Cents::new(400),
            tip: Cents::ZERO,
            external_ref_no: None,
        }],
        paid_at: ts,
    }).await.unwrap();
}

async fn seed_report_store(
    app: &PosTestApp,
    ts: chrono::DateTime<Utc>,
) -> (String, String, String, String) {
    let now = ts.to_rfc3339();
    let term_id = Uuid::now_v7().to_string();
    let staff_id = Uuid::now_v7().to_string();
    let star_id = Uuid::now_v7().to_string();
    let dog_id = Uuid::now_v7().to_string();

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
    }.insert(&app.db).await.unwrap();

    pos_terminals::ActiveModel {
        id: Set(term_id.clone()),
        name: Set("POS 1".into()),
        default_station: Set("BAR".into()),
        printer_device_uri: Set(None),
        drawer_port_uri: Set(None),
        created_at: Set(now.clone()),
    }.insert(&app.db).await.unwrap();

    staff_users::ActiveModel {
        id: Set(staff_id.clone()),
        name: Set("Alex".into()),
        pin_hash: Set("hash".into()),
        role: Set("MANAGER".into()),
        hourly_rate_cents: Set(3200),
        archived_at: Set(None),
        created_at: Set(now.clone()),
    }.insert(&app.db).await.unwrap();

    for (id, name, price, cost) in [(&star_id, "Flat White", 550, 135), (&dog_id, "Fruit Toast", 400, 250)] {
        products::ActiveModel {
            id: Set(id.clone()),
            name: Set(name.into()),
            product_type: Set("SINGLE".into()),
            base_price_cents: Set(price),
            estimated_cost_cents: Set(cost),
            tax_rate_bps: Set(1500),
            prep_station: Set("BAR".into()),
            daily_stock_remaining: Set(None),
            barcode: Set(None),
            recipe_guide_markdown: Set(None),
            is_sold_out: Set(false),
            archived_at: Set(None),
            created_at: Set(now.clone()),
        }.insert(&app.db).await.unwrap();
    }

    let sess = open_session(&app.db, OpenSessionRequest {
        terminal_id: term_id,
        cashier_id: staff_id.clone(),
        opening_cash_cents: Cents::new(20_000),
        checklist_snapshot_json: "{}".into(),
        opened_at: ts,
    }).await.unwrap();

    (sess.id, staff_id, star_id, dog_id)
}
