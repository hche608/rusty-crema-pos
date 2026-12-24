use super::error::KdsError;
use super::models::{
    BumpOrderItemRequest, CourseActionRequest, ExpoCompleteRequest, StationItemView,
    StationQueueResponse, StationTicketGroup,
};
use crate::entities::{order_events, order_items, orders};
use crate::shared::next_chain_hash;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    QueryOrder, Set, TransactionTrait,
};
use serde_json::json;
use std::collections::BTreeMap;
use uuid::Uuid;

pub async fn list_station_queue(
    db: &DatabaseConnection,
    station: &str,
) -> Result<StationQueueResponse, KdsError> {
    let station_upper = normalize_station(station)?;
    let paid_orders = orders::Entity::find()
        .filter(orders::Column::Status.eq("PAID"))
        .order_by_asc(orders::Column::PaidAt)
        .all(db)
        .await?;

    let mut tickets = Vec::new();
    for ord in paid_orders {
        let pending = load_pending_station_items(db, &ord.id, &ord.service_type, &station_upper).await?;
        if !pending.is_empty() {
            tickets.push(StationTicketGroup {
                order_id: ord.id,
                order_no: ord.order_no,
                service_type: ord.service_type,
                table_number: ord.table_number,
                paid_at: ord.paid_at,
                items: pending,
            });
        }
    }
    Ok(StationQueueResponse {
        station: station_upper,
        tickets,
    })
}

async fn load_pending_station_items<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
    service_type: &str,
    station: &str,
) -> Result<Vec<StationItemView>, KdsError> {
    let items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.eq(order_id))
        .filter(order_items::Column::PrepStation.eq(station))
        .all(conn)
        .await?;
    Ok(items
        .into_iter()
        .filter(|it| it.prepared_quantity < it.quantity)
        .map(|it| StationItemView {
            item_id: it.id,
            product_name: it.product_name_snapshot,
            dining_option: service_type.to_string(),
            quantity: it.quantity,
            prepared_quantity: it.prepared_quantity,
            course_number: it.course_number,
            course_status: it.course_status,
            modifiers_snapshot_json: it.modifiers_snapshot_json,
        })
        .collect())
}

pub async fn bump_order_item(
    db: &DatabaseConnection,
    order_id: &str,
    item_id: &str,
    req: BumpOrderItemRequest,
) -> Result<bool, KdsError> {
    if req.bump_qty <= 0 {
        return Err(KdsError::InvalidBumpQuantity(req.bump_qty));
    }
    let txn = db.begin().await?;
    require_paid_order(&txn, order_id).await?;
    apply_item_bump(&txn, order_id, item_id, req.bump_qty).await?;

    let all_items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.eq(order_id))
        .all(&txn)
        .await?;
    let all_ready = !all_items.is_empty()
        && all_items
            .iter()
            .all(|it| it.prepared_quantity == it.quantity);

    append_kds_event(
        &txn,
        order_id,
        "KDS_ITEM_BUMPED",
        &req.actor_id,
        json!({ "item_id": item_id, "bump_qty": req.bump_qty, "all_ready": all_ready }),
        &req.bumped_at.to_rfc3339(),
    )
    .await?;
    txn.commit().await?;
    Ok(all_ready)
}

async fn apply_item_bump<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
    item_id: &str,
    bump_qty: i64,
) -> Result<(), KdsError> {
    let item = order_items::Entity::find_by_id(item_id)
        .one(conn)
        .await?
        .ok_or_else(|| KdsError::ItemNotFound(item_id.to_string()))?;
    if item.order_id != order_id {
        return Err(KdsError::ItemNotFound(item_id.to_string()));
    }
    if item.course_status != "FIRED" {
        return Err(KdsError::CourseHeld(item.course_number));
    }
    let new_prepared = item.prepared_quantity + bump_qty;
    if new_prepared > item.quantity {
        return Err(KdsError::BumpOverflow {
            item_id: item.id,
            prepared: new_prepared,
            total: item.quantity,
        });
    }
    let mut active: order_items::ActiveModel = item.into();
    active.prepared_quantity = Set(new_prepared);
    active.update(conn).await?;
    Ok(())
}

pub async fn fire_order_course(
    db: &DatabaseConnection,
    order_id: &str,
    req: CourseActionRequest,
) -> Result<u64, KdsError> {
    let txn = db.begin().await?;
    require_paid_order(&txn, order_id).await?;
    let items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.eq(order_id))
        .filter(order_items::Column::CourseNumber.eq(req.course_number))
        .all(&txn)
        .await?;
    let mut fired_count = 0u64;
    for it in items {
        if it.course_status == "HELD" {
            let mut active: order_items::ActiveModel = it.into();
            active.course_status = Set("FIRED".to_string());
            active.update(&txn).await?;
            fired_count += 1;
        }
    }
    append_kds_event(
        &txn,
        order_id,
        "COURSE_FIRED",
        &req.actor_id,
        json!({ "course_number": req.course_number, "fired_items": fired_count }),
        &req.fired_at.to_rfc3339(),
    )
    .await?;
    txn.commit().await?;
    Ok(fired_count)
}

pub async fn expo_complete_order(
    db: &DatabaseConnection,
    order_id: &str,
    req: ExpoCompleteRequest,
) -> Result<(), KdsError> {
    let txn = db.begin().await?;
    let ord = require_paid_order(&txn, order_id).await?;
    ensure_all_items_prepared(&txn, order_id).await?;
    let mut active: orders::ActiveModel = ord.into();
    active.status = Set("COMPLETED".to_string());
    active.update(&txn).await?;
    append_kds_event(
        &txn,
        order_id,
        "ORDER_COMPLETED",
        &req.actor_id,
        json!({ "order_id": order_id }),
        &req.completed_at.to_rfc3339(),
    )
    .await?;
    txn.commit().await?;
    Ok(())
}

async fn require_paid_order<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
) -> Result<orders::Model, KdsError> {
    let ord = orders::Entity::find_by_id(order_id)
        .one(conn)
        .await?
        .ok_or_else(|| KdsError::OrderNotFound(order_id.to_string()))?;
    if ord.status != "PAID" {
        return Err(KdsError::InvalidOrderState {
            order_id: ord.id,
            status: ord.status,
        });
    }
    Ok(ord)
}

async fn ensure_all_items_prepared<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
) -> Result<(), KdsError> {
    let items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.eq(order_id))
        .all(conn)
        .await?;
    let mut pending_by_station: BTreeMap<String, i64> = BTreeMap::new();
    for it in items {
        let rem = it.quantity - it.prepared_quantity;
        if rem > 0 {
            *pending_by_station.entry(it.prep_station).or_insert(0) += rem;
        }
    }
    if !pending_by_station.is_empty() {
        let details = pending_by_station
            .into_iter()
            .map(|(st, cnt)| format!("{st}:{cnt}"))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(KdsError::IncompleteItems(details));
    }
    Ok(())
}

fn normalize_station(raw: &str) -> Result<String, KdsError> {
    let upper = raw.trim().to_ascii_uppercase();
    match upper.as_str() {
        "BAR" | "CABINET" | "KITCHEN" => Ok(upper),
        _ => Err(KdsError::InvalidStation(raw.to_string())),
    }
}

async fn append_kds_event<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
    event_type: &str,
    actor_id: &str,
    payload: serde_json::Value,
    created_at: &str,
) -> Result<(), KdsError> {
    let last = order_events::Entity::find()
        .filter(order_events::Column::OrderId.eq(order_id))
        .order_by_desc(order_events::Column::CreatedAt)
        .order_by_desc(order_events::Column::Id)
        .one(conn)
        .await?;
    let payload_str = payload.to_string();
    let prev_hash = last.as_ref().map(|r| r.event_hash.as_str());
    let event_hash = next_chain_hash(prev_hash, &payload_str);

    order_events::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        order_id: Set(order_id.to_string()),
        event_type: Set(event_type.to_string()),
        actor_id: Set(actor_id.to_string()),
        payload_json: Set(payload_str),
        prev_hash: Set(last.map(|r| r.event_hash)),
        event_hash: Set(event_hash),
        created_at: Set(created_at.to_string()),
    }
    .insert(conn)
    .await?;
    Ok(())
}
