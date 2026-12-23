use super::{error::OrderError, models::OrderSnapshot};
use crate::entities::{order_events, order_items, order_payments, orders, pos_sessions};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder};

pub async fn load_order_snapshot<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
) -> Result<OrderSnapshot, OrderError> {
    let order = orders::Entity::find_by_id(order_id.to_string())
        .one(conn)
        .await?
        .ok_or_else(|| OrderError::OrderNotFound(order_id.to_string()))?;

    let items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.eq(order_id))
        .all(conn)
        .await?;

    let payments = order_payments::Entity::find()
        .filter(order_payments::Column::OrderId.eq(order_id))
        .all(conn)
        .await?;

    Ok(OrderSnapshot { order, items, payments })
}

pub async fn find_by_client_order_id<C: ConnectionTrait>(
    conn: &C,
    client_order_id: &str,
) -> Result<Option<orders::Model>, OrderError> {
    Ok(orders::Entity::find()
        .filter(orders::Column::ClientOrderId.eq(client_order_id))
        .one(conn)
        .await?)
}

pub async fn require_open_session<C: ConnectionTrait>(
    conn: &C,
    session_id: &str,
) -> Result<pos_sessions::Model, OrderError> {
    let session = pos_sessions::Entity::find_by_id(session_id.to_string())
        .one(conn)
        .await?
        .ok_or_else(|| OrderError::SessionNotOpen(session_id.to_string()))?;
    if session.status != "OPEN" {
        return Err(OrderError::SessionNotOpen(session_id.to_string()));
    }
    Ok(session)
}

pub async fn next_order_no<C: ConnectionTrait>(
    conn: &C,
    business_date: &str,
) -> Result<i64, OrderError> {
    let count = orders::Entity::find()
        .filter(orders::Column::BusinessDate.eq(business_date))
        .count(conn)
        .await?;
    Ok(count as i64 + 1)
}

pub async fn load_latest_session_event<C: ConnectionTrait>(
    conn: &C,
    session_id: &str,
) -> Result<Option<order_events::Model>, OrderError> {
    Ok(order_events::Entity::find()
        .filter(order_events::Column::SessionId.eq(session_id))
        .order_by_desc(order_events::Column::SessionSeq)
        .one(conn)
        .await?)
}
