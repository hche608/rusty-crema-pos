mod common;

use axum::{
    body::{to_bytes, Body},
    http::{Method, Request, StatusCode},
};
use common::harness::PosTestApp;
use crema_pos::entities::{pos_terminals, staff_users, store_settings};
use sea_orm::{ActiveModelTrait, Set};
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

// Requirement traceability markers:
// REQ-SEC-01 REQ-SEC-02 REQ-SEC-03 REQ-SEC-04

async fn send_json(
    app: &PosTestApp,
    method: Method,
    uri: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    let body = match payload {
        Some(v) => {
            builder = builder.header("content-type", "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let resp = app.router.clone().oneshot(builder.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let parsed = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, parsed)
}

async fn seed_http_store(app: &PosTestApp) -> (String, String) {
    let now = "2026-12-23T00:00:00Z".to_string();
    let term_id = Uuid::now_v7().to_string();
    let staff_id = Uuid::now_v7().to_string();

    store_settings::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        store_name: Set("CremaPOS HTTP".into()),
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
        name: Set("HTTP POS".into()),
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
        hourly_rate_cents: Set(3200),
        archived_at: Set(None),
        created_at: Set(now),
    }
    .insert(&app.db)
    .await
    .unwrap();

    (term_id, staff_id)
}

#[tokio::test]
async fn req_sec_01_to_04_end_to_end_http_domain_routes_and_error_mapping() {
    let app = PosTestApp::new().await;
    let (term_id, staff_id) = seed_http_store(&app).await;

    // 1. Open session via HTTP -> 201 CREATED
    let (st, sess) = send_json(&app, Method::POST, "/api/v1/sessions/open", Some(json!({
        "terminal_id": term_id,
        "cashier_id": staff_id,
        "opening_cash_cents": 20000,
        "checklist_snapshot_json": "{}",
        "opened_at": "2026-12-23T00:00:00Z"
    }))).await;
    assert_eq!(st, StatusCode::CREATED);
    let session_id = sess["id"].as_str().unwrap().to_string();

    // 2. Create catalog product via HTTP -> 201 CREATED
    let (st, prod) = send_json(&app, Method::POST, "/api/v1/catalog/products", Some(json!({
        "id": null,
        "name": "Flat White",
        "product_type": "SINGLE",
        "base_price": 550,
        "estimated_cost": 135,
        "tax_rate": 1500,
        "prep_station": "BAR",
        "daily_stock_remaining": null,
        "barcode": null,
        "recipe_guide_markdown": null
    }))).await;
    assert_eq!(st, StatusCode::CREATED);
    let prod_id = prod["id"].as_str().unwrap().to_string();

    // 3. Checkout order via HTTP -> 201 CREATED, then attempt close while IN_PROGRESS -> 409 CONFLICT
    let (st, ord_snap) = send_json(&app, Method::POST, "/api/v1/orders", Some(json!({
        "client_order_id": "http-ord-001",
        "session_id": session_id,
        "actor_id": staff_id,
        "customer_id": null,
        "service_type": "TAKEAWAY",
        "table_number": null,
        "discount": 0,
        "lines": [{
            "product_id": prod_id,
            "product_name": "Flat White",
            "prep_station": "BAR",
            "dining_option": "TAKEAWAY",
            "unit_price": 550,
            "estimated_cost": 135,
            "tax_rate": 1500,
            "quantity": 1,
            "modifiers_json": "[]",
            "signature": "fw:std"
        }],
        "payments": [{ "method": "EFTPOS", "amount": 550, "tip": 0, "external_ref_no": null }],
        "paid_at": "2026-12-23T00:05:00Z"
    }))).await;
    assert_eq!(st, StatusCode::CREATED);
    let item_id = ord_snap["items"][0]["id"].as_str().unwrap().to_string();

    let (st_block, _) = send_json(&app, Method::POST, &format!("/api/v1/sessions/{session_id}/close"), Some(json!({
        "session_id": session_id,
        "actor_id": staff_id,
        "approver_id": null,
        "counted_cash_cents": 20000,
        "closed_at": "2026-12-23T01:00:00Z"
    }))).await;
    assert_eq!(st_block, StatusCode::CONFLICT);

    // 4. Bump item on KDS via HTTP -> 200 OK, query Z-Report -> 200 OK, close session -> 200 OK
    let (st_bump, _) = send_json(&app, Method::POST, &format!("/api/v1/kds/items/{item_id}/bump"), Some(json!({
        "bump_qty": 1,
        "bumped_at": "2026-12-23T00:07:00Z"
    }))).await;
    assert_eq!(st_bump, StatusCode::OK);

    let (st_z, z) = send_json(&app, Method::GET, "/api/v1/reports/z-report?business_date=2026-12-23", None).await;
    assert_eq!(st_z, StatusCode::OK);
    assert_eq!(z["net_sales"], 550);

    let (st_close, _) = send_json(&app, Method::POST, &format!("/api/v1/sessions/{session_id}/close"), Some(json!({
        "session_id": session_id,
        "actor_id": staff_id,
        "approver_id": null,
        "counted_cash_cents": 20000,
        "closed_at": "2026-12-23T01:00:00Z"
    }))).await;
    assert_eq!(st_close, StatusCode::OK);
    app.assert_system_invariants().await;
}
