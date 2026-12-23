use super::{error::ApiError, state::AppState};
use crate::{
    entities::{staff_time_entries, waste_logs},
    operations::{
        clock_in_staff, clock_out_staff, deduct_recipe_inventory, record_waste_log,
        verify_staff_pin, AuthenticatedStaff, ClockInRequest, ClockOutRequest,
        InventoryDeductionItem, RecordWasteRequest, VerifyPinRequest,
    },
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::post,
    Json, Router,
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct DeductRecipeHttpRequest {
    pub units_sold: i64,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/staff/verify-pin", post(handle_verify_pin))
        .route("/staff/:staff_id/clock-in", post(handle_clock_in))
        .route("/staff/:staff_id/clock-out", post(handle_clock_out))
        .route("/inventory/products/:product_id/deduct", post(handle_deduct_recipe))
        .route("/waste-logs", post(handle_record_waste))
}

async fn handle_verify_pin(
    State(state): State<AppState>,
    Json(req): Json<VerifyPinRequest>,
) -> Result<Json<AuthenticatedStaff>, ApiError> {
    let staff = verify_staff_pin(&state.db, req).await?;
    Ok(Json(staff))
}

async fn handle_clock_in(
    State(state): State<AppState>,
    Path(staff_id): Path<String>,
    Json(mut req): Json<ClockInRequest>,
) -> Result<(StatusCode, Json<staff_time_entries::Model>), ApiError> {
    req.staff_id = staff_id;
    let entry = clock_in_staff(&state.db, req).await?;
    Ok((StatusCode::CREATED, Json(entry)))
}

async fn handle_clock_out(
    State(state): State<AppState>,
    Path(staff_id): Path<String>,
    Json(mut req): Json<ClockOutRequest>,
) -> Result<Json<staff_time_entries::Model>, ApiError> {
    req.staff_id = staff_id;
    let entry = clock_out_staff(&state.db, req).await?;
    Ok(Json(entry))
}

async fn handle_deduct_recipe(
    State(state): State<AppState>,
    Path(product_id): Path<String>,
    Json(req): Json<DeductRecipeHttpRequest>,
) -> Result<Json<Vec<InventoryDeductionItem>>, ApiError> {
    let items = deduct_recipe_inventory(&state.db, &product_id, req.units_sold).await?;
    Ok(Json(items))
}

async fn handle_record_waste(
    State(state): State<AppState>,
    Json(req): Json<RecordWasteRequest>,
) -> Result<(StatusCode, Json<waste_logs::Model>), ApiError> {
    let log = record_waste_log(&state.db, req).await?;
    Ok((StatusCode::CREATED, Json(log)))
}
