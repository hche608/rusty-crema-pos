use super::{error::ApiError, state::AppState};
use crate::{
    catalog::{
        attach_modifier_group, consume_daily_stock_atomic, resolve_barcode_scan,
        set_product_sold_out, upsert_product, BarcodeScanResult, StockDeductionResult,
        UpsertProductRequest,
    },
    entities::{product_modifier_groups, products},
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, patch, post},
    Json, Router,
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct AttachGroupHttpRequest {
    pub group_id: String,
    pub sort_order: i64,
    pub disabled_modifier_ids_json: String,
}

#[derive(Debug, Deserialize)]
pub struct SoldOutHttpRequest {
    pub is_sold_out: bool,
}

#[derive(Debug, Deserialize)]
pub struct ConsumeStockHttpRequest {
    pub quantity: i64,
}

#[derive(Debug, Deserialize)]
pub struct BarcodeQuery {
    pub code: String,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/products", post(handle_upsert_product))
        .route("/products/:product_id/modifier-groups", post(handle_attach_group))
        .route("/products/:product_id/sold-out", patch(handle_set_sold_out))
        .route("/products/:product_id/consume-stock", post(handle_consume_stock))
        .route("/barcode/scan", get(handle_barcode_scan))
}

async fn handle_upsert_product(
    State(state): State<AppState>,
    Json(req): Json<UpsertProductRequest>,
) -> Result<(StatusCode, Json<products::Model>), ApiError> {
    let model = upsert_product(&state.db, req).await?;
    Ok((StatusCode::CREATED, Json(model)))
}

async fn handle_attach_group(
    State(state): State<AppState>,
    Path(product_id): Path<String>,
    Json(req): Json<AttachGroupHttpRequest>,
) -> Result<(StatusCode, Json<product_modifier_groups::Model>), ApiError> {
    let attached = attach_modifier_group(
        &state.db,
        &product_id,
        &req.group_id,
        req.sort_order,
        &req.disabled_modifier_ids_json,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(attached)))
}

async fn handle_set_sold_out(
    State(state): State<AppState>,
    Path(product_id): Path<String>,
    Json(req): Json<SoldOutHttpRequest>,
) -> Result<Json<products::Model>, ApiError> {
    let updated = set_product_sold_out(&state.db, &product_id, req.is_sold_out).await?;
    Ok(Json(updated))
}

async fn handle_consume_stock(
    State(state): State<AppState>,
    Path(product_id): Path<String>,
    Json(req): Json<ConsumeStockHttpRequest>,
) -> Result<Json<StockDeductionResult>, ApiError> {
    let deducted = consume_daily_stock_atomic(&state.db, &product_id, req.quantity).await?;
    Ok(Json(deducted))
}

async fn handle_barcode_scan(
    State(state): State<AppState>,
    Query(query): Query<BarcodeQuery>,
) -> Result<Json<BarcodeScanResult>, ApiError> {
    let result = resolve_barcode_scan(&state.db, &query.code).await?;
    Ok(Json(result))
}
