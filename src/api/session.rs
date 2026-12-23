use super::{error::ApiError, state::AppState};
use crate::{
    entities::{cash_drawer_movements, pos_sessions},
    session::{
        close_session, open_session, record_drawer_movement, CloseSessionRequest,
        CloseSessionSummary, DrawerMovementType, OpenSessionRequest,
    },
    shared::Cents,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::post,
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct DrawerMovementHttpRequest {
    pub actor_id: String,
    pub movement_type: DrawerMovementType,
    pub amount: Cents,
    pub reason: String,
    pub created_at: DateTime<Utc>,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/open", post(handle_open_session))
        .route("/:session_id/close", post(handle_close_session))
        .route("/:session_id/drawer-movements", post(handle_drawer_movement))
}

async fn handle_open_session(
    State(state): State<AppState>,
    Json(req): Json<OpenSessionRequest>,
) -> Result<(StatusCode, Json<pos_sessions::Model>), ApiError> {
    let created = open_session(&state.db, req).await?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn handle_close_session(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
    Json(mut req): Json<CloseSessionRequest>,
) -> Result<Json<CloseSessionSummary>, ApiError> {
    req.session_id = session_id;
    let summary = close_session(&state.db, req).await?;
    Ok(Json(summary))
}

async fn handle_drawer_movement(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
    Json(req): Json<DrawerMovementHttpRequest>,
) -> Result<(StatusCode, Json<cash_drawer_movements::Model>), ApiError> {
    let movement = record_drawer_movement(
        &state.db,
        &session_id,
        &req.actor_id,
        req.movement_type,
        req.amount,
        &req.reason,
        req.created_at,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(movement)))
}
