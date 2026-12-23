use super::{
    catalog, hardware, kds, loyalty, operations, order, report, session, state::AppState,
};
use axum::{http::StatusCode, routing::get, Json, Router};
use serde_json::{json, Value};

/// Stateless health-only router preserved for lightweight boot checks.
pub fn router() -> Router {
    Router::new().route("/api/v1/health", get(health))
}

/// Full stateful HTTP router mounting all 8 domain subrouters under `/api/v1`.
pub fn router_with_state(state: AppState) -> Router {
    Router::new()
        .route("/api/v1/health", get(health))
        .nest("/api/v1/sessions", session::routes())
        .nest("/api/v1/catalog", catalog::routes())
        .nest("/api/v1/orders", order::routes())
        .nest("/api/v1/kds", kds::routes())
        .nest("/api/v1/hardware", hardware::routes())
        .nest("/api/v1/loyalty", loyalty::routes())
        .nest("/api/v1/operations", operations::routes())
        .nest("/api/v1/reports", report::routes())
        .with_state(state)
}

async fn health() -> (StatusCode, Json<Value>) {
    (
        StatusCode::OK,
        Json(json!({
            "status": "ok",
            "service": "crema-pos",
            "version": env!("CARGO_PKG_VERSION")
        })),
    )
}
