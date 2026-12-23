use super::{error::ApiError, state::AppState};
use crate::{
    entities::parked_carts,
    order::{
        create_order, edit_order_before_completion, refund_order, upsert_parked_cart,
        CreateOrderRequest, OrderEditRequest, OrderSnapshot, ParkCartRequest, RefundOrderRequest,
    },
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{patch, post},
    Json, Router,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/parked-carts", post(handle_upsert_parked_cart))
        .route("/", post(handle_create_order))
        .route("/:order_id/items/:item_id/edit", patch(handle_edit_order))
        .route("/:order_id/refund", post(handle_refund_order))
}

async fn handle_upsert_parked_cart(
    State(state): State<AppState>,
    Json(req): Json<ParkCartRequest>,
) -> Result<Json<parked_carts::Model>, ApiError> {
    let cart = upsert_parked_cart(&state.db, req).await?;
    Ok(Json(cart))
}

async fn handle_create_order(
    State(state): State<AppState>,
    Json(req): Json<CreateOrderRequest>,
) -> Result<(StatusCode, Json<OrderSnapshot>), ApiError> {
    let snapshot = create_order(&state.db, req).await?;
    Ok((StatusCode::CREATED, Json(snapshot)))
}

async fn handle_edit_order(
    State(state): State<AppState>,
    Path((order_id, item_id)): Path<(String, String)>,
    Json(mut req): Json<OrderEditRequest>,
) -> Result<Json<OrderSnapshot>, ApiError> {
    req.order_id = order_id;
    req.item_id = item_id;
    let snapshot = edit_order_before_completion(&state.db, req).await?;
    Ok(Json(snapshot))
}

async fn handle_refund_order(
    State(state): State<AppState>,
    Path(order_id): Path<String>,
    Json(mut req): Json<RefundOrderRequest>,
) -> Result<Json<OrderSnapshot>, ApiError> {
    req.order_id = order_id;
    let snapshot = refund_order(&state.db, req).await?;
    Ok(Json(snapshot))
}
