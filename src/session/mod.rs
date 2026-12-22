//! POS shift sessions, session-anchored business_date locking, pre-close guards
//! (blocking IN_PROGRESS orders, auto-abandoning expired parked_carts, truncating open staff
//! timeclock entries), drawer movements, and append-only audit logs.

use crate::{
    entities::{
        audit_logs, cash_drawer_movements, orders, parked_carts, pos_sessions,
        staff_time_entries, store_settings,
    },
    shared::{resolve_business_date, Cents},
};
use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, DbErr, EntityTrait, PaginatorTrait,
    QueryFilter, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("Store settings have not been initialized")]
    StoreNotConfigured,
    #[error("Terminal {0} already has an OPEN POS session")]
    SessionAlreadyOpen(String),
    #[error("POS session {0} not found")]
    SessionNotFound(String),
    #[error("POS session {0} is already CLOSED")]
    SessionAlreadyClosed(String),
    #[error("Cannot close session {session_id}: {in_progress_count} order(s) still IN_PROGRESS")]
    InProgressOrdersBlockClose {
        session_id: String,
        in_progress_count: u64,
    },
    #[error("Invalid business date configuration: {0}")]
    InvalidBusinessDate(String),
    #[error("Invalid drawer movement amount: must be strictly positive")]
    InvalidDrawerAmount,
    #[error("Database error: {0}")]
    Database(#[from] DbErr),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenSessionRequest {
    pub terminal_id: String,
    pub cashier_id: String,
    pub opening_cash_cents: Cents,
    pub checklist_snapshot_json: String,
    pub opened_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloseSessionRequest {
    pub session_id: String,
    pub actor_id: String,
    pub approver_id: Option<String>,
    pub counted_cash_cents: Cents,
    pub closed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloseSessionSummary {
    pub session: pos_sessions::Model,
    pub abandoned_carts_cleaned: u64,
    pub auto_closed_time_entries: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DrawerMovementType {
    CashIn,
    PettyExpense,
}

impl DrawerMovementType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CashIn => "CASH_IN",
            Self::PettyExpense => "PETTY_EXPENSE",
        }
    }
}

/// Opens a new POS shift session on `terminal_id`, freezing `business_date` according to
/// `store_settings.timezone` and `store_settings.business_day_cutoff_time`.
pub async fn open_session(
    db: &DatabaseConnection,
    req: OpenSessionRequest,
) -> Result<pos_sessions::Model, SessionError> {
    let txn = db.begin().await?;

    let existing_open = pos_sessions::Entity::find()
        .filter(pos_sessions::Column::TerminalId.eq(&req.terminal_id))
        .filter(pos_sessions::Column::Status.eq("OPEN"))
        .count(&txn)
        .await?;

    if existing_open > 0 {
        return Err(SessionError::SessionAlreadyOpen(req.terminal_id));
    }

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

    let config_snapshot = json!({
        "store_name": settings.store_name,
        "timezone": settings.timezone,
        "business_day_cutoff_time": settings.business_day_cutoff_time,
        "tax_mode": settings.tax_mode,
        "default_tax_rate_bps": settings.default_tax_rate_bps,
        "cash_rounding_cents": settings.cash_rounding_cents,
        "deployment_mode": settings.deployment_mode,
    })
    .to_string();

    let session_id = Uuid::now_v7().to_string();
    let opened_at_iso = req.opened_at.to_rfc3339();

    let created = pos_sessions::ActiveModel {
        id: Set(session_id.clone()),
        terminal_id: Set(req.terminal_id),
        cashier_id: Set(req.cashier_id.clone()),
        business_date: Set(business_date.clone()),
        config_snapshot_json: Set(config_snapshot),
        checklist_snapshot_json: Set(req.checklist_snapshot_json),
        opening_cash_cents: Set(req.opening_cash_cents.as_i64()),
        expected_cash_cents: Set(req.opening_cash_cents.as_i64()),
        counted_cash_cents: Set(None),
        variance_cents: Set(None),
        status: Set("OPEN".to_string()),
        opened_at: Set(opened_at_iso.clone()),
        closed_at: Set(None),
    }
    .insert(&txn)
    .await?;

    append_audit_log(
        &txn,
        &req.cashier_id,
        None,
        "SESSION_OPENED",
        json!({
            "session_id": session_id,
            "business_date": business_date,
            "opening_cash_cents": req.opening_cash_cents.as_i64(),
        })
        .to_string(),
        &opened_at_iso,
    )
    .await?;

    txn.commit().await?;
    Ok(created)
}

/// Records a petty cash payout (`PETTY_EXPENSE`) or float drop (`CASH_IN`) and updates
/// `pos_sessions.expected_cash_cents` atomically.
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
    let session = pos_sessions::Entity::find_by_id(session_id.to_string())
        .one(&txn)
        .await?
        .ok_or_else(|| SessionError::SessionNotFound(session_id.to_string()))?;

    if session.status != "OPEN" {
        return Err(SessionError::SessionAlreadyClosed(session_id.to_string()));
    }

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
    let mut session_active: pos_sessions::ActiveModel = session.into();
    session_active.expected_cash_cents = Set(new_expected);
    session_active.update(&txn).await?;

    append_audit_log(
        &txn,
        actor_id,
        None,
        "CASH_DRAWER_MOVEMENT",
        json!({
            "session_id": session_id,
            "movement_type": movement_type.as_str(),
            "amount_cents": amount.as_i64(),
            "reason": reason,
        })
        .to_string(),
        &created_at_iso,
    )
    .await?;

    txn.commit().await?;
    Ok(movement)
}

/// Closes an active POS shift session with strict pre-close guards:
/// 1. Hard-blocks (`InProgressOrdersBlockClose` -> HTTP 409) if any order in the session is still `IN_PROGRESS`.
/// 2. Auto-abandons all unconverted `ACTIVE` `parked_carts` on the session's terminal.
/// 3. Auto-closes any unclosed `staff_time_entries` (`clock_out_at IS NULL`) with `auto_closed = true`.
/// 4. Computes `variance_cents = counted_cash_cents - expected_cash_cents` and writes an immutable `audit_logs` record.
pub async fn close_session(
    db: &DatabaseConnection,
    req: CloseSessionRequest,
) -> Result<CloseSessionSummary, SessionError> {
    let txn = db.begin().await?;

    let session = pos_sessions::Entity::find_by_id(req.session_id.clone())
        .one(&txn)
        .await?
        .ok_or_else(|| SessionError::SessionNotFound(req.session_id.clone()))?;

    if session.status != "OPEN" {
        return Err(SessionError::SessionAlreadyClosed(req.session_id));
    }

    // Guard 1: Hard block if any order in this session is still IN_PROGRESS
    let in_progress_count = orders::Entity::find()
        .filter(orders::Column::SessionId.eq(&session.id))
        .filter(orders::Column::FulfillmentStatus.eq("IN_PROGRESS"))
        .count(&txn)
        .await?;

    if in_progress_count > 0 {
        return Err(SessionError::InProgressOrdersBlockClose {
            session_id: session.id,
            in_progress_count,
        });
    }

    let closed_at_iso = req.closed_at.to_rfc3339();

    // Guard 2: Auto-abandon lingering ACTIVE parked_carts on this terminal
    let active_carts = parked_carts::Entity::find()
        .filter(parked_carts::Column::TerminalId.eq(&session.terminal_id))
        .filter(parked_carts::Column::Status.eq("ACTIVE"))
        .all(&txn)
        .await?;

    let abandoned_carts_cleaned = active_carts.len() as u64;
    for cart in active_carts {
        let next_version = cart.version + 1;
        let mut active_cart: parked_carts::ActiveModel = cart.into();
        active_cart.status = Set("ABANDONED".to_string());
        active_cart.version = Set(next_version);
        active_cart.updated_at = Set(closed_at_iso.clone());
        active_cart.update(&txn).await?;
    }

    // Guard 3: Truncate unclosed staff_time_entries and mark auto_closed = true
    let open_entries = staff_time_entries::Entity::find()
        .filter(staff_time_entries::Column::ClockOutAt.is_null())
        .all(&txn)
        .await?;

    let auto_closed_time_entries = open_entries.len() as u64;
    for entry in open_entries {
        let mut active_entry: staff_time_entries::ActiveModel = entry.into();
        active_entry.clock_out_at = Set(Some(closed_at_iso.clone()));
        active_entry.auto_closed = Set(true);
        active_entry.update(&txn).await?;
    }

    let variance_cents = req.counted_cash_cents.as_i64() - session.expected_cash_cents;
    let session_id = session.id.clone();
    let business_date = session.business_date.clone();
    let expected_cash_cents = session.expected_cash_cents;

    let mut session_active: pos_sessions::ActiveModel = session.into();
    session_active.counted_cash_cents = Set(Some(req.counted_cash_cents.as_i64()));
    session_active.variance_cents = Set(Some(variance_cents));
    session_active.status = Set("CLOSED".to_string());
    session_active.closed_at = Set(Some(closed_at_iso.clone()));
    let closed_session = session_active.update(&txn).await?;

    append_audit_log(
        &txn,
        &req.actor_id,
        req.approver_id.as_deref(),
        "SESSION_CLOSED",
        json!({
            "session_id": session_id,
            "business_date": business_date,
            "expected_cash_cents": expected_cash_cents,
            "counted_cash_cents": req.counted_cash_cents.as_i64(),
            "variance_cents": variance_cents,
            "abandoned_carts_cleaned": abandoned_carts_cleaned,
            "auto_closed_time_entries": auto_closed_time_entries,
        })
        .to_string(),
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

async fn append_audit_log<C: sea_orm::ConnectionTrait>(
    conn: &C,
    actor_id: &str,
    approver_id: Option<&str>,
    action_type: &str,
    payload_json: String,
    created_at_iso: &str,
) -> Result<(), DbErr> {
    audit_logs::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        actor_id: Set(actor_id.to_string()),
        approver_id: Set(approver_id.map(str::to_string)),
        action_type: Set(action_type.to_string()),
        payload_json: Set(payload_json),
        created_at: Set(created_at_iso.to_string()),
    }
    .insert(conn)
    .await?;
    Ok(())
}
