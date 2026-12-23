use super::{
    error::SessionError,
    guards::{ensure_no_open_session, ensure_no_unclosed_orders},
    models::{CloseSessionRequest, CloseSessionSummary, DrawerMovementType, OpenSessionRequest},
};
use crate::{
    entities::{cash_drawer_movements, pos_sessions, store_settings},
    shared::{resolve_business_date, Cents},
};
use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, PaginatorTrait, QueryFilter,
    Set, TransactionTrait,
};
use uuid::Uuid;

pub async fn open_session(
    db: &DatabaseConnection,
    req: OpenSessionRequest,
) -> Result<pos_sessions::Model, SessionError> {
    if req.opening_cash_cents.as_i64() < 0 {
        return Err(SessionError::InvalidDrawerAmount);
    }

    let txn = db.begin().await?;
    ensure_no_open_session(&txn, &req.terminal_id).await?;
    let business_date = compute_session_business_date(&txn, req.opened_at).await?;

    let created = pos_sessions::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        terminal_id: Set(req.terminal_id),
        cashier_id: Set(req.cashier_id),
        business_date: Set(business_date),
        status: Set("OPEN".to_string()),
        opening_cash_cents: Set(req.opening_cash_cents.as_i64()),
        expected_cash_cents: Set(req.opening_cash_cents.as_i64()),
        counted_cash_cents: Set(None),
        cash_variance_cents: Set(None),
        checklist_snapshot_json: Set(req.checklist_snapshot_json),
        opened_at: Set(req.opened_at.to_rfc3339()),
        closed_at: Set(None),
    }
    .insert(&txn)
    .await?;

    txn.commit().await?;
    Ok(created)
}

pub async fn record_drawer_movement(
    db: &DatabaseConnection,
    session_id: &str,
    actor_id: &str,
    movement_type: DrawerMovementType,
    amount: Cents,
    reason: &str,
    created_at: DateTime<Utc>,
) -> Result<cash_drawer_movements::Model, SessionError> {
    let signed_delta = match movement_type {
        DrawerMovementType::PayIn => amount.as_i64(),
        DrawerMovementType::PayOut | DrawerMovementType::SafeDrop => -amount.as_i64(),
    };
    if amount.as_i64() <= 0 {
        return Err(SessionError::InvalidDrawerAmount);
    }

    let txn = db.begin().await?;
    let session = load_open_session_for_update(&txn, session_id).await?;
    let next_expected = session.expected_cash_cents + signed_delta;

    let mut active_sess: pos_sessions::ActiveModel = session.into();
    active_sess.expected_cash_cents = Set(next_expected);
    active_sess.update(&txn).await?;

    let movement = cash_drawer_movements::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        session_id: Set(session_id.to_string()),
        actor_id: Set(actor_id.to_string()),
        movement_type: Set(movement_type.as_db_str().to_string()),
        amount_cents: Set(signed_delta),
        reason: Set(reason.to_string()),
        created_at: Set(created_at.to_rfc3339()),
    }
    .insert(&txn)
    .await?;

    txn.commit().await?;
    Ok(movement)
}

pub async fn close_session(
    db: &DatabaseConnection,
    req: CloseSessionRequest,
) -> Result<CloseSessionSummary, SessionError> {
    let txn = db.begin().await?;
    let session = load_open_session_for_update(&txn, &req.session_id).await?;
    ensure_no_unclosed_orders(&txn, &req.session_id).await?;

    let expected = session.expected_cash_cents;
    let counted = req.counted_cash_cents.as_i64();
    let variance = counted - expected;
    let business_date = session.business_date.clone();

    let mut active: pos_sessions::ActiveModel = session.into();
    active.status = Set("CLOSED".to_string());
    active.counted_cash_cents = Set(Some(counted));
    active.cash_variance_cents = Set(Some(variance));
    active.closed_at = Set(Some(req.closed_at.to_rfc3339()));
    active.update(&txn).await?;

    let remaining = pos_sessions::Entity::find()
        .filter(pos_sessions::Column::BusinessDate.eq(&business_date))
        .filter(pos_sessions::Column::Status.eq("OPEN"))
        .count(&txn)
        .await?;

    txn.commit().await?;
    Ok(CloseSessionSummary {
        session_id: req.session_id,
        business_date,
        expected_cash: Cents::new(expected),
        counted_cash: Cents::new(counted),
        cash_variance: Cents::new(variance),
        remaining_open_sessions_on_business_date: remaining,
    })
}

async fn compute_session_business_date<C: sea_orm::ConnectionTrait>(
    conn: &C,
    opened_at: DateTime<Utc>,
) -> Result<String, SessionError> {
    let settings = store_settings::Entity::find()
        .one(conn)
        .await?
        .ok_or(SessionError::StoreNotConfigured)?;
    resolve_business_date(opened_at, &settings.timezone, &settings.business_day_cutoff_time)
        .map_err(SessionError::InvalidBusinessDate)
}

async fn load_open_session_for_update<C: sea_orm::ConnectionTrait>(
    conn: &C,
    session_id: &str,
) -> Result<pos_sessions::Model, SessionError> {
    let session = pos_sessions::Entity::find_by_id(session_id.to_string())
        .one(conn)
        .await?
        .ok_or_else(|| SessionError::SessionNotFound(session_id.to_string()))?;
    if session.status != "OPEN" {
        return Err(SessionError::SessionAlreadyClosed(session_id.to_string()));
    }
    Ok(session)
}
