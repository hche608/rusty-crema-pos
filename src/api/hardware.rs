use super::{error::ApiError, state::AppState};
use crate::{
    entities::print_jobs,
    hardware::{dispatch_incremental_prep_tickets, retry_pending_print_jobs, RetryWorkerStats},
};
use axum::{
    extract::{Path, State},
    routing::post,
    Json, Router,
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct RetryJobsHttpRequest {
    pub max_retries: Option<i64>,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/orders/:order_id/print-tickets", post(handle_dispatch_tickets))
        .route("/print-jobs/retry", post(handle_retry_jobs))
}

async fn handle_dispatch_tickets(
    State(state): State<AppState>,
    Path(order_id): Path<String>,
) -> Result<Json<Vec<print_jobs::Model>>, ApiError> {
    let jobs =
        dispatch_incremental_prep_tickets(&state.db, state.printer.as_ref(), &order_id).await?;
    Ok(Json(jobs))
}

async fn handle_retry_jobs(
    State(state): State<AppState>,
    Json(req): Json<RetryJobsHttpRequest>,
) -> Result<Json<RetryWorkerStats>, ApiError> {
    let max_retries = req.max_retries.unwrap_or(5);
    let stats = retry_pending_print_jobs(&state.db, state.printer.as_ref(), max_retries).await?;
    Ok(Json(stats))
}
