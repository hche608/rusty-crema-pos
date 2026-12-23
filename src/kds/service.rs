use super::{
    error::KdsError,
    models::{BumpItemResult, FireCourseResult, StationQueueItem, StationTicketGroup},
};
use crate::entities::{order_items, orders};
use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    QueryOrder, Set, TransactionTrait,
};
use std::collections::BTreeMap;

/// Queries active (`IN_PROGRESS`) orders containing uncompleted items routed to `station`
/// (`BAR`, `CABINET`, or `KITCHEN`), grouped by order in chronological `paid_at` order.
pub async fn list_station_queue(
    db: &DatabaseConnection,
    station: &str,
) -> Result<Vec<StationTicketGroup>, KdsError> {
    let active_orders = orders::Entity::find()
        .filter(orders::Column::FulfillmentStatus.eq("IN_PROGRESS"))
        .order_by_asc(orders::Column::PaidAt)
        .all(db)
        .await?;

    let mut grouped: BTreeMap<String, StationTicketGroup> = BTreeMap::new();
    for ord in &active_orders {
        grouped.insert(
            ord.id.clone(),
            StationTicketGroup {
                order_id: ord.id.clone(),
                order_no: ord.order_no,
                service_type: ord.service_type.clone(),
                table_number: ord.table_number.clone(),
                fulfillment_status: ord.fulfillment_status.clone(),
                paid_at: ord.paid_at.clone(),
                items: Vec::new(),
            },
        );
    }

    let station_items = order_items::Entity::find()
        .filter(order_items::Column::EffectivePrepStation.eq(station))
        .all(db)
        .await?;

    for item in station_items {
        if item.prepared_quantity >= item.quantity {
            continue;
        }
        if let Some(group) = grouped.get_mut(&item.order_id) {
            group.items.push(StationQueueItem {
                item_id: item.id,
                product_name: item.product_name_snapshot,
                dining_option: item.dining_option,
                course_no: item.course_no,
                fire_status: item.fire_status,
                quantity: item.quantity,
                prepared_quantity: item.prepared_quantity,
                allergy_alert: item.allergy_alert,
                kitchen_note: item.kitchen_note,
                modifiers_snapshot_json: item.modifiers_snapshot_json,
            });
        }
    }

    Ok(grouped.into_values().filter(|g| !g.items.is_empty()).collect())
}

/// Marks `bump_qty` units of an item as prepared (`prepared_quantity += bump_qty`).
/// Automatically transitions `orders.fulfillment_status` to `"COMPLETED"` once every
/// line item across all stations on the order reaches `prepared_quantity == quantity`.
pub async fn bump_order_item(
    db: &DatabaseConnection,
    item_id: &str,
    bump_qty: i64,
    bumped_at: DateTime<Utc>,
) -> Result<BumpItemResult, KdsError> {
    let txn = db.begin().await?;
    let item = order_items::Entity::find_by_id(item_id.to_string())
        .one(&txn)
        .await?
        .ok_or_else(|| KdsError::OrderItemNotFound(item_id.to_string()))?;

    if item.fire_status != "FIRED" {
        return Err(KdsError::ItemStillHeld(item_id.to_string()));
    }
    let remaining = item.quantity - item.prepared_quantity;
    if bump_qty <= 0 || bump_qty > remaining {
        return Err(KdsError::InvalidBumpQuantity {
            item_id: item_id.to_string(),
            requested: bump_qty,
            remaining,
        });
    }

    let new_prepared = item.prepared_quantity + bump_qty;
    let total_qty = item.quantity;
    let order_id = item.order_id.clone();

    let mut active_item: order_items::ActiveModel = item.into();
    active_item.prepared_quantity = Set(new_prepared);
    active_item.update(&txn).await?;

    let order_completed = sync_order_fulfillment_state(&txn, &order_id, bumped_at).await?;
    txn.commit().await?;

    Ok(BumpItemResult {
        item_id: item_id.to_string(),
        prepared_quantity: new_prepared,
        quantity: total_qty,
        order_completed,
    })
}

/// Places all unprinted items in `course_no` on `HELD` status prior to firing.
pub async fn hold_order_course(
    db: &DatabaseConnection,
    order_id: &str,
    course_no: i64,
) -> Result<u64, KdsError> {
    let items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.eq(order_id))
        .filter(order_items::Column::CourseNo.eq(course_no))
        .all(db)
        .await?;

    let mut held_count = 0_u64;
    for item in items {
        if item.prepared_quantity < item.quantity && item.fire_status != "HELD" {
            let mut active: order_items::ActiveModel = item.into();
            active.fire_status = Set("HELD".to_string());
            active.update(db).await?;
            held_count += 1;
        }
    }
    Ok(held_count)
}

/// Fires all `HELD` items belonging to `course_no` on `order_id` so KDS stations & printers release them.
pub async fn fire_order_course(
    db: &DatabaseConnection,
    order_id: &str,
    course_no: i64,
    fired_at: DateTime<Utc>,
) -> Result<FireCourseResult, KdsError> {
    let fired_iso = fired_at.to_rfc3339();
    let items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.eq(order_id))
        .filter(order_items::Column::CourseNo.eq(course_no))
        .filter(order_items::Column::FireStatus.eq("HELD"))
        .all(db)
        .await?;

    let fired_item_count = items.len() as u64;
    for item in items {
        let mut active: order_items::ActiveModel = item.into();
        active.fire_status = Set("FIRED".to_string());
        active.fired_at = Set(Some(fired_iso.clone()));
        active.update(db).await?;
    }

    Ok(FireCourseResult {
        order_id: order_id.to_string(),
        course_no,
        fired_item_count,
    })
}

async fn sync_order_fulfillment_state<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
    ts: DateTime<Utc>,
) -> Result<bool, KdsError> {
    let order = orders::Entity::find_by_id(order_id.to_string())
        .one(conn)
        .await?
        .ok_or_else(|| KdsError::OrderNotFound(order_id.to_string()))?;

    let all_items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.eq(order_id))
        .all(conn)
        .await?;

    let all_done = !all_items.is_empty()
        && all_items.iter().all(|i| i.prepared_quantity >= i.quantity);
    let now_iso = ts.to_rfc3339();

    let mut active: orders::ActiveModel = order.clone().into();
    if order.brewing_started_at.is_none() {
        active.brewing_started_at = Set(Some(now_iso.clone()));
    }
    if all_done {
        active.fulfillment_status = Set("COMPLETED".to_string());
        active.ready_at = Set(Some(now_iso));
    }
    active.update(conn).await?;
    Ok(all_done)
}
