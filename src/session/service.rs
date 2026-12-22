use super::{
    error::SessionError,
    guards::{
        abandon_active_carts, append_audit_log, auto_close_time_entries,
        ensure_no_in_progress_orders,
    },
    models::{CloseSessionRequest, CloseSessionSummary, DrawerMovementType, OpenSessionRequest},
};
use crate::{
    entities::{cash_drawer_movements, pos_sessions, store_settings},
    shared::{resolve_business_date, Cents},
};
use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait,
    PaginatorTrait, QueryFilter, Set, TransactionTrait,
};
use serde_json::json;
use uuid::Uuid;

pub async fn open_session(
    db: &DatabaseConnection,
    req: OpenSessionRequest,
) -> Result<pos_sessions::Model, SessionError> {
    let txn = db.begin().await?;
    ensure_terminal_idle(&txn, &req.terminal_id).await?;

    let settings = store_settings::Entity::find()
        .one(&txn)
        .await?
        .ok_or(SessionError::StoreNotConfigured)?;
    let business_date = resolve_business_date(
        req.opened_at,
        &settings.timezone,
        &settings.business_day_cutoff_time,
    )
    .map_err(SessionError::InvalidBusinessDate)?;

    let session_id = Uuid::now_v7().to_string();
    let opened_at_iso = req.opened_at.to_rfc3339();
    let created = insert_open_session(&txn, &req, &session_id, &business_date, &settings, &opened_at_iso).await?;

    append_audit_log(
        &txn,
        &req.cashier_id,
        None,
        "SESSION_OPENED",
        json!({ "session_id": session_id, "business_date": business_date }).to_string(),
        &opened_at_iso,
    )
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
    if amount.as_i64() <= 0 {
        return Err(SessionError::InvalidDrawerAmount);
    }

    let txn = db.begin().await?;
    let session = load_open_session(&txn, session_id).await?;
    let delta = match movement_type {
        DrawerMovementType::CashIn => amount.as_i64(),
        DrawerMovementType::PettyExpense => -amount.as_i64(),
    };

    let created_at_iso = created_at.to_rfc3339();
    let movement = cash_drawer_movements::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        session_id: Set(session_id.to_string()),
        actor_id: Set(actor_id.to_string()),
        movement_type: Set(movement_type.as_str().to_string()),
        amount_cents: Set(amount.as_i64()),
        reason: Set(reason.to_string()),
        created_at: Set(created_at_iso.clone()),
    }
    .insert(&txn)
    .await?;

    let new_expected = session.expected_cash_cents + delta;
    let mut active: pos_sessions::ActiveModel = session.into();
    active.expected_cash_cents = Set(new_expected);
    active.update(&txn).await?;

    append_audit_log(
        &txn,
        actor_id,
        None,
        "CASH_DRAWER_MOVEMENT",
        json!({ "session_id": session_id, "movement_type": movement_type.as_str(), "amount_cents": amount.as_i64() }).to_string(),
        &created_at_iso,
    )
    .await?;

    txn.commit().await?;
    Ok(movement)
}

pub async fn close_session(
    db: &DatabaseConnection,
    req: CloseSessionRequest,
) -> Result<CloseSessionSummary, SessionError> {
    let txn = db.begin().await?;
    let session = load_open_session(&txn, &req.session_id).await?;
    ensure_no_in_progress_orders(&txn, &session.id).await?;

    let closed_at_iso = req.closed_at.to_rfc3339();
    let abandoned_carts_cleaned = abandon_active_carts(&txn, &session.terminal_id, &closed_at_iso).await?;
    let auto_closed_time_entries = auto_close_time_entries(&txn, &closed_at_iso).await?;

    let variance_cents = req.counted_cash_cents.as_i64() - session.expected_cash_cents;
    let session_id = session.id.clone();
    let mut active: pos_sessions::ActiveModel = session.into();
    active.counted_cash_cents = Set(Some(req.counted_cash_cents.as_i64()));
    active.variance_cents = Set(Some(variance_cents));
    active.status = Set("CLOSED".to_string());
    active.closed_at = Set(Some(closed_at_iso.clone()));
    let closed_session = active.update(&txn).await?;

    append_audit_log(
        &txn,
        &req.actor_id,
        req.approver_id.as_deref(),
        "SESSION_CLOSED",
        json!({ "session_id": session_id, "variance_cents": variance_cents }).to_string(),
        &closed_at_iso,
    )
    .await?;

    txn.commit().await?;
    Ok(CloseSessionSummary {
        session: closed_session,
        abandoned_carts_cleaned,
        auto_closed_time_entries,
    })
}

async fn ensure_terminal_idle<C: ConnectionTrait>(conn: &C, terminal_id: &str) -> Result<(), SessionError> {
    let count = pos_sessions::Entity::find()
        .filter(pos_sessions::Column::TerminalId.eq(terminal_id))
        .filter(pos_sessions::Column::Status.eq("OPEN"))
        .count(conn)
        .await?;
    if count > 0 {
        return Err(SessionError::SessionAlreadyOpen(terminal_id.to_string()));
    }
    Ok(())
}

async fn load_open_session<C: ConnectionTrait>(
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

async fn insert_open_session<C: ConnectionTrait>(
    conn: &C,
    req: &OpenSessionRequest,
    session_id: &str,
    business_date: &str,
    settings: &store_settings::Model,
    opened_at_iso: &str,
) -> Result<pos_sessions::Model, SessionError> {
    let config_snapshot = json!({
        "timezone": settings.timezone,
        "business_day_cutoff_time": settings.business_day_cutoff_time,
        "default_tax_rate_bps": settings.default_tax_rate_bps,
        "deployment_mode": settings.deployment_mode,
    })
    .to_string();

    Ok(pos_sessions::ActiveModel {
        id: Set(session_id.to_string()),
        terminal_id: Set(req.terminal_id.clone()),
        cashier_id: Set(req.cashier_id.clone()),
        business_date: Set(business_date.to_string()),
        config_snapshot_json: Set(config_snapshot),
        checklist_snapshot_json: Set(req.checklist_snapshot_json.clone()),
        opening_cash_cents: Set(req.opening_cash_cents.as_i64()),
        expected_cash_cents: Set(req.opening_cash_cents.as_i64()),
        counted_cash_cents: Set(None),
        variance_cents: Set(None),
        status: Set("OPEN".to_string()),
        opened_at: Set(opened_at_iso.to_string()),
        closed_at: Set(None),
    }
    .insert(conn)
    .await?)
}
