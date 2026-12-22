mod common;

use axum::http::StatusCode;
use common::harness::PosTestApp;

// Requirement traceability markers (to be expanded into full BDD assertions per REQ-*):
// REQ-POS-01 REQ-POS-02 REQ-POS-03 REQ-POS-04 REQ-POS-05 REQ-POS-06 REQ-POS-07

#[tokio::test]
async fn smoke_health_and_invariants() {
    let app = PosTestApp::new().await;
    assert_eq!(app.get_health().await, StatusCode::OK);
    app.assert_system_invariants().await;
}
