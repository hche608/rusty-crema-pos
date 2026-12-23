use super::{error::ApiError, state::AppState};
use crate::kds::{
    bump_order_item, fire_order_course, hold_order_course, list_station_queue, BumpItemResult,
    FireCourseResult, StationTicketGroup,
};
use axum::{
    extract::{Path, State},
    routing::{get, post},
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
pub struct BumpItemHttpRequest {
    pub bump_qty: i64,
    pub bumped_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct FireCourseHttpRequest {
    pub fired_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct HoldCourseHttpResponse {
    pub order_id: String,
    pub course_no: i64,
    pub held_item_count: u64,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/stations/:station/queue", get(handle_station_queue))
        .route("/items/:item_id/bump", post(handle_bump_item))
        .route("/orders/:order_id/courses/:course_no/hold", post(handle_hold_course))
        .route("/orders/:order_id/courses/:course_no/fire", post(handle_fire_course))
}

async fn handle_station_queue(
    State(state): State<AppState>,
    Path(station): Path<String>,
) -> Result<Json<Vec<StationTicketGroup>>, ApiError> {
    let queue = list_station_queue(&state.db, &station).await?;
    Ok(Json(queue))
}

async fn handle_bump_item(
    State(state): State<AppState>,
    Path(item_id): Path<String>,
    Json(req): Json<BumpItemHttpRequest>,
) -> Result<Json<BumpItemResult>, ApiError> {
    let result = bump_order_item(&state.db, &item_id, req.bump_qty, req.bumped_at).await?;
    Ok(Json(result))
}

async fn handle_hold_course(
    State(state): State<AppState>,
    Path((order_id, course_no)): Path<(String, i64)>,
) -> Result<Json<HoldCourseHttpResponse>, ApiError> {
    let held_item_count = hold_order_course(&state.db, &order_id, course_no).await?;
    Ok(Json(HoldCourseHttpResponse {
        order_id,
        course_no,
        held_item_count,
    }))
}

async fn handle_fire_course(
    State(state): State<AppState>,
    Path((order_id, course_no)): Path<(String, i64)>,
    Json(req): Json<FireCourseHttpRequest>,
) -> Result<Json<FireCourseResult>, ApiError> {
    let fired = fire_order_course(&state.db, &order_id, course_no, req.fired_at).await?;
    Ok(Json(fired))
}
