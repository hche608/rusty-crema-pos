mod common;

use axum::{
    body::{to_bytes, Body},
    http::{Method, Request, StatusCode},
};
use common::harness::PosTestApp;
use crema_pos::entities::{inventory_consumption_rules, inventory_items, products, staff_users};
use sea_orm::{ActiveModelTrait, Set};
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

// Requirement traceability markers:
// REQ-OPS-01 REQ-OPS-02 REQ-OPS-03 REQ-OPS-04

async fn post_json(app: &PosTestApp, uri: &str, payload: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(payload.to_string()))
        .unwrap();
    let resp = app.router.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn seed_ops_fixtures(app: &PosTestApp) -> (String, String, String) {
    let now = "2026-12-23T00:00:00Z".to_string();
    let staff_id = Uuid::now_v7().to_string();
    let prod_id = Uuid::now_v7().to_string();
    let inv_id = Uuid::now_v7().to_string();

    staff_users::ActiveModel {
        id: Set(staff_id.clone()),
        name: Set("Alex".into()),
        pin_hash: Set("sha256:1234".into()),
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
        created_at: Set(now.clone()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    inventory_items::ActiveModel {
        id: Set(inv_id.clone()),
        name: Set("Espresso Beans (g)".into()),
        unit: Set("g".into()),
        current_qty: Set(100),
        par_level_qty: Set(20),
        last_counted_at: Set(now),
    }
    .insert(&app.db)
    .await
    .unwrap();

    inventory_consumption_rules::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        product_id: Set(prod_id.clone()),
        modifier_id: Set(None),
        inventory_item_id: Set(inv_id.clone()),
        quantity_per_unit: Set(18),
    }
    .insert(&app.db)
    .await
    .unwrap();

    (staff_id, prod_id, inv_id)
}

#[tokio::test]
async fn req_ops_01_to_04_pin_auth_timeclock_recipe_deduction_and_waste() {
    let app = PosTestApp::new().await;
    let (staff_id, prod_id, inv_id) = seed_ops_fixtures(&app).await;

    // 1. PIN authentication: wrong PIN -> 401 UNAUTHORIZED, valid PIN -> 200 OK
    let (st_bad, _) = post_json(&app, "/api/v1/operations/staff/verify-pin", json!({
        "staff_id": staff_id,
        "pin_hash": "wrong"
    })).await;
    assert_eq!(st_bad, StatusCode::UNAUTHORIZED);

    let (st_ok, auth) = post_json(&app, "/api/v1/operations/staff/verify-pin", json!({
        "staff_id": staff_id,
        "pin_hash": "sha256:1234"
    })).await;
    assert_eq!(st_ok, StatusCode::OK);
    assert_eq!(auth["role"], "BARISTA");

    // 2. Timeclock clock-in -> 201 CREATED, duplicate clock-in -> 409 CONFLICT, clock-out -> 200 OK
    let (st_in, _) = post_json(&app, &format!("/api/v1/operations/staff/{staff_id}/clock-in"), json!({
        "staff_id": staff_id,
        "business_date": "2026-12-23",
        "clock_in_at": "2026-12-23T00:00:00Z"
    })).await;
    assert_eq!(st_in, StatusCode::CREATED);

    let (st_dup, _) = post_json(&app, &format!("/api/v1/operations/staff/{staff_id}/clock-in"), json!({
        "staff_id": staff_id,
        "business_date": "2026-12-23",
        "clock_in_at": "2026-12-23T00:05:00Z"
    })).await;
    assert_eq!(st_dup, StatusCode::CONFLICT);

    let (st_out, out) = post_json(&app, &format!("/api/v1/operations/staff/{staff_id}/clock-out"), json!({
        "staff_id": staff_id,
        "break_minutes": 15,
        "clock_out_at": "2026-12-23T04:00:00Z"
    })).await;
    assert_eq!(st_out, StatusCode::OK);
    assert_eq!(out["break_minutes"], 15);

    // 3. Recipe consumption deduction (4 cups * 18g = 72g -> remaining 28g) + waste log (10g -> 18g)
    let (st_ded, ded) = post_json(&app, &format!("/api/v1/operations/inventory/products/{prod_id}/deduct"), json!({
        "units_sold": 4
    })).await;
    assert_eq!(st_ded, StatusCode::OK);
    assert_eq!(ded[0]["remaining_qty"], 28);

    let (st_waste, _) = post_json(&app, "/api/v1/operations/waste-logs", json!({
        "session_id": null,
        "actor_id": staff_id,
        "approver_id": null,
        "inventory_item_id": inv_id,
        "product_id": prod_id,
        "quantity": 10,
        "unit_cost_cents": 40,
        "reason": "Grinder dial-in purge",
        "created_at": "2026-12-23T01:00:00Z"
    })).await;
    assert_eq!(st_waste, StatusCode::CREATED);

    // Over-deducting beyond 18g -> 409 CONFLICT
    let (st_insuff, _) = post_json(&app, &format!("/api/v1/operations/inventory/products/{prod_id}/deduct"), json!({
        "units_sold": 2
    })).await;
    assert_eq!(st_insuff, StatusCode::CONFLICT);
    app.assert_system_invariants().await;
}
