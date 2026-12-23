mod common;

use chrono::{TimeZone, Utc};
use common::harness::PosTestApp;
use crema_pos::{
    entities::{pos_terminals, products, staff_users, store_settings},
    kds::{
        bump_order_item, fire_order_course, hold_order_course, list_station_queue, KdsError,
    },
    order::{create_order, CheckoutLineInput, CheckoutPaymentInput, CreateOrderRequest},
    session::{open_session, OpenSessionRequest},
    shared::{Cents, TaxBps},
};
use sea_orm::{ActiveModelTrait, Set};
use uuid::Uuid;

// Requirement traceability markers:
// REQ-KDS-01 REQ-KDS-02 REQ-KDS-03 REQ-KDS-04 REQ-KDS-05

#[tokio::test]
async fn req_kds_01_to_05_multi_station_queues_item_bump_and_course_hold_fire() {
    let app = PosTestApp::new().await;
    let ts = Utc.with_ymd_and_hms(2026, 12, 23, 0, 0, 0).unwrap();
    let (session_id, staff_id, bar_id, kitchen_id) = seed_kds_env(&app, ts).await;
    let snap = create_multi_course_order(&app, &session_id, &staff_id, &bar_id, &kitchen_id, ts).await;

    let bar_item_id = snap.items.iter().find(|i| i.effective_prep_station == "BAR").unwrap().id.clone();
    let kitchen_item_id = snap.items.iter().find(|i| i.effective_prep_station == "KITCHEN").unwrap().id.clone();

    // 1. Place Course 1 on HELD -> bumping HELD item must fail
    assert_eq!(hold_order_course(&app.db, &snap.order.id, 1).await.unwrap(), 2);
    let held_err = bump_order_item(&app.db, &kitchen_item_id, 1, ts).await;
    assert!(matches!(held_err, Err(KdsError::ItemStillHeld(_))));

    // 2. Fire Course 1 -> BAR & KITCHEN queues each see their own station ticket
    assert_eq!(fire_order_course(&app.db, &snap.order.id, 1, ts).await.unwrap().fired_item_count, 2);
    assert_eq!(list_station_queue(&app.db, "BAR").await.unwrap().len(), 1);
    assert_eq!(list_station_queue(&app.db, "KITCHEN").await.unwrap().len(), 1);

    // 3. Partial bump on BAR (1 of 2 cups) keeps order IN_PROGRESS
    let b1 = bump_order_item(&app.db, &bar_item_id, 1, ts).await.unwrap();
    assert_eq!(b1.prepared_quantity, 1);
    assert!(!b1.order_completed);

    // 4. Finish BAR (2 of 2) -> BAR queue clears while KITCHEN remains active
    let b2 = bump_order_item(&app.db, &bar_item_id, 1, ts).await.unwrap();
    assert!(!b2.order_completed);
    assert!(list_station_queue(&app.db, "BAR").await.unwrap().is_empty());

    // 5. Bump KITCHEN (1 of 1) -> Expo marks entire order COMPLETED
    let b3 = bump_order_item(&app.db, &kitchen_item_id, 1, ts).await.unwrap();
    assert!(b3.order_completed);
    assert!(list_station_queue(&app.db, "KITCHEN").await.unwrap().is_empty());
    app.assert_system_invariants().await;
}

async fn create_multi_course_order(
    app: &PosTestApp,
    session_id: &str,
    staff_id: &str,
    bar_id: &str,
    kitchen_id: &str,
    ts: chrono::DateTime<Utc>,
) -> crema_pos::order::OrderSnapshot {
    create_order(
        &app.db,
        CreateOrderRequest {
            client_order_id: "kds-ord-001".into(),
            session_id: session_id.into(),
            actor_id: staff_id.into(),
            customer_id: None,
            service_type: "DINE_IN".into(),
            table_number: Some("T7".into()),
            discount: Cents::ZERO,
            lines: vec![
                CheckoutLineInput {
                    product_id: bar_id.into(),
                    product_name: "Flat White".into(),
                    prep_station: "BAR".into(),
                    dining_option: "DINE_IN".into(),
                    unit_price: Cents::new(550),
                    estimated_cost: Cents::new(135),
                    tax_rate: TaxBps::new(1500),
                    quantity: 2,
                    modifiers_json: "[]".into(),
                    signature: "fw:std".into(),
                },
                CheckoutLineInput {
                    product_id: kitchen_id.into(),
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
            payments: vec![CheckoutPaymentInput {
                method: "EFTPOS".into(),
                amount: Cents::new(3550),
                tip: Cents::ZERO,
                external_ref_no: None,
            }],
            paid_at: ts,
        },
    )
    .await
    .unwrap()
}

async fn seed_kds_env(
    app: &PosTestApp,
    ts: chrono::DateTime<Utc>,
) -> (String, String, String, String) {
    let now = ts.to_rfc3339();
    let term_id = Uuid::now_v7().to_string();
    let staff_id = Uuid::now_v7().to_string();
    let bar_id = Uuid::now_v7().to_string();
    let kitchen_id = Uuid::now_v7().to_string();

    store_settings::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        store_name: Set("CremaPOS".into()),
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
        role: Set("BARISTA".into()),
        hourly_rate_cents: Set(2800),
        archived_at: Set(None),
        created_at: Set(now.clone()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    for (id, name, price, station) in [(&bar_id, "Flat White", 550, "BAR"), (&kitchen_id, "Eggs Benedict", 2450, "KITCHEN")] {
        products::ActiveModel {
            id: Set(id.clone()),
            name: Set(name.into()),
            product_type: Set("SINGLE".into()),
            base_price_cents: Set(price),
            estimated_cost_cents: Set(200),
            tax_rate_bps: Set(1500),
            prep_station: Set(station.into()),
            daily_stock_remaining: Set(None),
            barcode: Set(None),
            recipe_guide_markdown: Set(None),
            is_sold_out: Set(false),
            archived_at: Set(None),
            created_at: Set(now.clone()),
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
        opened_at: ts,
    }).await.unwrap();

    (sess.id, staff_id, bar_id, kitchen_id)
}
