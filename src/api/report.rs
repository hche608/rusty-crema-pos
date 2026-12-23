use super::{error::ApiError, state::AppState};
use crate::report::{
    build_hourly_sales_buckets, build_menu_engineering_matrix, generate_z_report,
    HourlySalesBucket, MenuEngineeringItem, ZReportSummary,
};
use axum::{
    extract::{Query, State},
    routing::get,
    Json, Router,
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct HourlyBucketsQuery {
    pub business_date: String,
    pub timezone: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct BusinessDateQuery {
    pub business_date: String,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/hourly-sales", get(handle_hourly_sales))
        .route("/menu-engineering", get(handle_menu_engineering))
        .route("/z-report", get(handle_z_report))
}

async fn handle_hourly_sales(
    State(state): State<AppState>,
    Query(query): Query<HourlyBucketsQuery>,
) -> Result<Json<Vec<HourlySalesBucket>>, ApiError> {
    let tz = query.timezone.as_deref().unwrap_or("Pacific/Auckland");
    let buckets = build_hourly_sales_buckets(&state.db, &query.business_date, tz).await?;
    Ok(Json(buckets))
}

async fn handle_menu_engineering(
    State(state): State<AppState>,
    Query(query): Query<BusinessDateQuery>,
) -> Result<Json<Vec<MenuEngineeringItem>>, ApiError> {
    let items = build_menu_engineering_matrix(&state.db, &query.business_date).await?;
    Ok(Json(items))
}

async fn handle_z_report(
    State(state): State<AppState>,
    Query(query): Query<BusinessDateQuery>,
) -> Result<Json<ZReportSummary>, ApiError> {
    let z = generate_z_report(&state.db, &query.business_date).await?;
    Ok(Json(z))
}
