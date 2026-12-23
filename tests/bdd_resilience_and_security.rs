mod common;

use async_trait::async_trait;
use chrono::{TimeZone, Utc};
use common::harness::PosTestApp;
use crema_pos::{
    entities::{order_items, pos_terminals, products, staff_users, store_settings},
    hardware::{
        dispatch_incremental_prep_tickets, retry_pending_print_jobs, HardwareError, Printer,
    },
    order::{create_order, CheckoutLineInput, CheckoutPaymentInput, CreateOrderRequest},
    session::{open_session, OpenSessionRequest},
    shared::{Cents, TaxBps},
};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use uuid::Uuid;

// Requirement traceability markers:
// REQ-SYS-01 REQ-SYS-02 REQ-SYS-03 REQ-SYS-04

struct FaultInjectablePrinter {
    offline: AtomicBool,
    printed_tickets: Mutex<Vec<(String, String)>>,
}

impl FaultInjectablePrinter {
    fn new(offline: bool) -> Self {
        Self {
            offline: AtomicBool::new(offline),
            printed_tickets: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl Printer for FaultInjectablePrinter {
    async fn print_ticket(&self, station: &str, payload: &str) -> Result<(), HardwareError> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(HardwareError::PrinterOffline("192.168.1.50:9100".into()));
        }
        self.printed_tickets
            .lock()
            .unwrap()
            .push((station.to_string(), payload.to_string()));
        Ok(())
    }
}

#[tokio::test]
async fn req_sys_01_to_04_single_station_merge_held_isolation_delta_and_retry() {
    let app = PosTestApp::new().await;
    let ts = Utc.with_ymd_and_hms(2026, 12, 23, 0, 0, 0).unwrap();
    let (session_id, staff_id, bar_prod_id, kitchen_prod_id) = seed_single_station(&app, ts).await;

    let snap = create_order(
        &app.db,
        CreateOrderRequest {
            client_order_id: "hw-ord-001".into(),
            session_id,
            actor_id: staff_id,
            customer_id: None,
            service_type: "DINE_IN".into(),
            table_number: Some("T4".into()),
            discount: Cents::ZERO,
            lines: vec![
                CheckoutLineInput {
                    product_id: bar_prod_id,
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
                    product_id: kitchen_prod_id,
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
                amount: Cents::new(3000),
                tip: Cents::ZERO,
                external_ref_no: None,
            }],
            paid_at: ts,
        },
    )
    .await
    .unwrap();

    // Hold the kitchen course so it is excluded from initial print
    let kitchen_item = snap.items.iter().find(|i| i.effective_prep_station == "KITCHEN").unwrap().clone();
    let mut k_active: order_items::ActiveModel = kitchen_item.clone().into();
    k_active.fire_status = Set("HELD".into());
    k_active.update(&app.db).await.unwrap();

    // Printer initially offline -> job queued as FAILED without losing order
    let printer = FaultInjectablePrinter::new(true);
    let jobs = dispatch_incremental_prep_tickets(&app.db, &printer, &snap.order.id)
        .await
        .unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].status, "FAILED");

    // Printer recovers -> retry worker flushes BAR ticket; HELD kitchen item stays unprinted
    printer.offline.store(false, Ordering::SeqCst);
    let stats = retry_pending_print_jobs(&app.db, &printer, 5).await.unwrap();
    assert_eq!(stats.printed, 1);

    // Fire the HELD kitchen item -> incremental dispatch prints ONLY Eggs Benedict (not Flat White again)
    let mut k_fire: order_items::ActiveModel = kitchen_item.into();
    k_fire.fire_status = Set("FIRED".into());
    k_fire.update(&app.db).await.unwrap();

    let second_jobs = dispatch_incremental_prep_tickets(&app.db, &printer, &snap.order.id)
        .await
        .unwrap();
    assert_eq!(second_jobs.len(), 1);
    assert_eq!(second_jobs[0].status, "PRINTED");

    let tickets = printer.printed_tickets.lock().unwrap();
    assert_eq!(tickets.len(), 2);
    assert!(tickets[0].1.contains("[BAR PARTITION]") && !tickets[0].1.contains("Eggs Benedict"));
    assert!(tickets[1].1.contains("[KITCHEN PARTITION]") && !tickets[1].1.contains("Flat White"));

    app.assert_system_invariants().await;
}

async fn seed_single_station(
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
        deployment_mode: Set("SINGLE_STATION".into()),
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

    for (id, name, price, station) in [
        (&bar_id, "Flat White", 550, "BAR"),
        (&kitchen_id, "Eggs Benedict", 2450, "KITCHEN"),
    ] {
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

    let sess = open_session(
        &app.db,
        OpenSessionRequest {
            terminal_id: term_id,
            cashier_id: staff_id.clone(),
            opening_cash_cents: Cents::new(20_000),
            checklist_snapshot_json: "{}".into(),
            opened_at: ts,
        },
    )
    .await
    .unwrap();

    (sess.id, staff_id, bar_id, kitchen_id)
}
