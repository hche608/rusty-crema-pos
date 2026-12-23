use super::{error::ApiError, state::AppState};
use crate::loyalty::{
    adjust_customer_stamps, issue_gift_card, redeem_gift_card_atomic, refund_to_gift_card,
    CustomerStampStatus, GiftCardLedgerResult, IssueGiftCardRequest, RedeemGiftCardRequest,
    RefundGiftCardRequest, StampAdjustmentRequest,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::post,
    Json, Router,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/gift-cards/issue", post(handle_issue_gift_card))
        .route("/gift-cards/redeem", post(handle_redeem_gift_card))
        .route("/gift-cards/refund", post(handle_refund_gift_card))
        .route("/customers/:customer_id/stamps", post(handle_adjust_stamps))
}

async fn handle_issue_gift_card(
    State(state): State<AppState>,
    Json(req): Json<IssueGiftCardRequest>,
) -> Result<(StatusCode, Json<GiftCardLedgerResult>), ApiError> {
    let issued = issue_gift_card(&state.db, req).await?;
    Ok((StatusCode::CREATED, Json(issued)))
}

async fn handle_redeem_gift_card(
    State(state): State<AppState>,
    Json(req): Json<RedeemGiftCardRequest>,
) -> Result<Json<GiftCardLedgerResult>, ApiError> {
    let redeemed = redeem_gift_card_atomic(&state.db, req).await?;
    Ok(Json(redeemed))
}

async fn handle_refund_gift_card(
    State(state): State<AppState>,
    Json(req): Json<RefundGiftCardRequest>,
) -> Result<Json<GiftCardLedgerResult>, ApiError> {
    let refunded = refund_to_gift_card(&state.db, req).await?;
    Ok(Json(refunded))
}

async fn handle_adjust_stamps(
    State(state): State<AppState>,
    Path(customer_id): Path<String>,
    Json(mut req): Json<StampAdjustmentRequest>,
) -> Result<Json<CustomerStampStatus>, ApiError> {
    req.customer_id = customer_id;
    let status = adjust_customer_stamps(&state.db, req).await?;
    Ok(Json(status))
}
