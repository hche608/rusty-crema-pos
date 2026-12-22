use super::error::SessionError;
use crate::entities::{audit_logs, orders, parked_carts, staff_time_entries};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, PaginatorTrait,
    QueryFilter, Set,
};
use uuid::Uuid;

pub(crate) async fn ensure_no_in_progress_orders<C: ConnectionTrait>(
    conn: &C,
    session_id: &str,
) -> Result<(), SessionError> {
    let in_progress_count = orders::Entity::find()
        .filter(orders::Column::SessionId.eq(session_id))
        .filter(orders::Column::FulfillmentStatus.eq("IN_PROGRESS"))
        .count(conn)
        .await?;

    if in_progress_count > 0 {
        return Err(SessionError::InProgressOrdersBlockClose {
            session_id: session_id.to_string(),
            in_progress_count,
        });
    }
    Ok(())
}

pub(crate) async fn abandon_active_carts<C: ConnectionTrait>(
    conn: &C,
    terminal_id: &str,
    closed_at_iso: &str,
) -> Result<u64, DbErr> {
    let active_carts = parked_carts::Entity::find()
        .filter(parked_carts::Column::TerminalId.eq(terminal_id))
        .filter(parked_carts::Column::Status.eq("ACTIVE"))
        .all(conn)
        .await?;

    let count = active_carts.len() as u64;
    for cart in active_carts {
        let next_version = cart.version + 1;
        let mut active: parked_carts::ActiveModel = cart.into();
        active.status = Set("ABANDONED".to_string());
        active.version = Set(next_version);
        active.updated_at = Set(closed_at_iso.to_string());
        active.update(conn).await?;
    }
    Ok(count)
}

pub(crate) async fn auto_close_time_entries<C: ConnectionTrait>(
    conn: &C,
    closed_at_iso: &str,
) -> Result<u64, DbErr> {
    let open_entries = staff_time_entries::Entity::find()
        .filter(staff_time_entries::Column::ClockOutAt.is_null())
        .all(conn)
        .await?;

    let count = open_entries.len() as u64;
    for entry in open_entries {
        let mut active: staff_time_entries::ActiveModel = entry.into();
        active.clock_out_at = Set(Some(closed_at_iso.to_string()));
        active.auto_closed = Set(true);
        active.update(conn).await?;
    }
    Ok(count)
}

pub(crate) async fn append_audit_log<C: ConnectionTrait>(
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
