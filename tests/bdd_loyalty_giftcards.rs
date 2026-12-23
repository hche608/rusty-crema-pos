mod common;

use axum::{
    body::{to_bytes, Body},
    http::{Method, Request, StatusCode},
};
use common::harness::PosTestApp;
use crema_pos::entities::customers;
use sea_orm::{ActiveModelTrait, Set};
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

// Requirement traceability markers:
// REQ-POS-09 REQ-POS-10 REQ-POS-11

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

#[tokio::test]
async fn req_pos_09_to_11_gift_card_liability_ledger_and_stamp_clawback() {
    let app = PosTestApp::new().await;
    let cust_id = Uuid::now_v7().to_string();
    customers::ActiveModel {
        id: Set(cust_id.clone()),
        phone_or_code: Set("MBR-9001".into()),
        display_name: Set(Some("Sam".into())),
        stamp_balance: Set(2),
        total_orders: Set(5),
        created_at: Set("2026-12-23T00:00:00Z".into()),
    }
    .insert(&app.db)
    .await
    .unwrap();

    // 1. Issue $50.00 gift card -> 201 CREATED
    let (st, issued) = post_json(&app, "/api/v1/loyalty/gift-cards/issue", json!({
        "card_no": "GC-HTTP-01",
        "initial_amount": 5000,
        "expires_at": null,
        "issued_at": "2026-12-23T00:00:00Z"
    })).await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(issued["card"]["current_balance_cents"], 5000);

    // 2. Redeem $12.50 -> balance 3750; overdraft $40.00 -> 409 CONFLICT
    let (st_red, red) = post_json(&app, "/api/v1/loyalty/gift-cards/redeem", json!({
        "card_no": "GC-HTTP-01",
        "order_id": "ord-gc-1",
        "amount": 1250,
        "redeemed_at": "2026-12-23T00:05:00Z"
    })).await;
    assert_eq!(st_red, StatusCode::OK);
    assert_eq!(red["card"]["current_balance_cents"], 3750);

    let (st_over, _) = post_json(&app, "/api/v1/loyalty/gift-cards/redeem", json!({
        "card_no": "GC-HTTP-01",
        "order_id": "ord-gc-2",
        "amount": 4000,
        "redeemed_at": "2026-12-23T00:06:00Z"
    })).await;
    assert_eq!(st_over, StatusCode::CONFLICT);

    // 3. Original-path refund $5.50 back onto gift card -> balance 4300
    let (st_ref, ref_res) = post_json(&app, "/api/v1/loyalty/gift-cards/refund", json!({
        "card_no": "GC-HTTP-01",
        "order_id": "ord-gc-1",
        "amount": 550,
        "refunded_at": "2026-12-23T00:10:00Z"
    })).await;
    assert_eq!(st_ref, StatusCode::OK);
    assert_eq!(ref_res["card"]["current_balance_cents"], 4300);

    // 4. Accrue +2 stamps (2 -> 4), then claw back -3 stamps on refund (4 -> 1)
    let (st_acc, acc) = post_json(&app, &format!("/api/v1/loyalty/customers/{cust_id}/stamps"), json!({
        "customer_id": cust_id,
        "stamp_delta": 2,
        "increment_orders": true
    })).await;
    assert_eq!(st_acc, StatusCode::OK);
    assert_eq!(acc["stamp_balance"], 4);

    let (st_claw, claw) = post_json(&app, &format!("/api/v1/loyalty/customers/{cust_id}/stamps"), json!({
        "customer_id": cust_id,
        "stamp_delta": -3,
        "increment_orders": false
    })).await;
    assert_eq!(st_claw, StatusCode::OK);
    assert_eq!(claw["stamp_balance"], 1);

    app.assert_system_invariants().await;
}
