use super::{
    error::OperationsError,
    models::{
        AuthenticatedStaff, ClockInRequest, ClockOutRequest, InventoryDeductionItem,
        RecordWasteRequest, VerifyPinRequest,
    },
};
use crate::entities::{
    inventory_consumption_rules, inventory_items, staff_time_entries, staff_users, waste_logs,
};
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection,
    EntityTrait, PaginatorTrait, QueryFilter, Set, TransactionTrait,
};
use uuid::Uuid;

pub async fn verify_staff_pin(
    db: &DatabaseConnection,
    req: VerifyPinRequest,
) -> Result<AuthenticatedStaff, OperationsError> {
    let staff = staff_users::Entity::find_by_id(req.staff_id.clone())
        .one(db)
        .await?
        .filter(|s| s.archived_at.is_none())
        .ok_or(OperationsError::StaffNotFound(req.staff_id))?;

    if staff.pin_hash != req.pin_hash {
        return Err(OperationsError::InvalidPin);
    }

    Ok(AuthenticatedStaff {
        staff_id: staff.id,
        name: staff.name,
        role: staff.role,
        hourly_rate_cents: staff.hourly_rate_cents,
    })
}

pub async fn clock_in_staff(
    db: &DatabaseConnection,
    req: ClockInRequest,
) -> Result<staff_time_entries::Model, OperationsError> {
    let txn = db.begin().await?;
    staff_users::Entity::find_by_id(req.staff_id.clone())
        .one(&txn)
        .await?
        .filter(|s| s.archived_at.is_none())
        .ok_or_else(|| OperationsError::StaffNotFound(req.staff_id.clone()))?;

    let open_count = staff_time_entries::Entity::find()
        .filter(staff_time_entries::Column::StaffId.eq(&req.staff_id))
        .filter(staff_time_entries::Column::ClockOutAt.is_null())
        .count(&txn)
        .await?;
    if open_count > 0 {
        return Err(OperationsError::AlreadyClockedIn(req.staff_id));
    }

    let entry = staff_time_entries::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        staff_id: Set(req.staff_id),
        business_date: Set(req.business_date),
        clock_in_at: Set(req.clock_in_at.to_rfc3339()),
        clock_out_at: Set(None),
        break_minutes: Set(0),
        auto_closed: Set(false),
    }
    .insert(&txn)
    .await?;

    txn.commit().await?;
    Ok(entry)
}

pub async fn clock_out_staff(
    db: &DatabaseConnection,
    req: ClockOutRequest,
) -> Result<staff_time_entries::Model, OperationsError> {
    if req.break_minutes < 0 {
        return Err(OperationsError::Validation("break_minutes cannot be negative".into()));
    }
    let open = staff_time_entries::Entity::find()
        .filter(staff_time_entries::Column::StaffId.eq(&req.staff_id))
        .filter(staff_time_entries::Column::ClockOutAt.is_null())
        .one(db)
        .await?
        .ok_or_else(|| OperationsError::NotClockedIn(req.staff_id))?;

    let mut active: staff_time_entries::ActiveModel = open.into();
    active.clock_out_at = Set(Some(req.clock_out_at.to_rfc3339()));
    active.break_minutes = Set(req.break_minutes);
    Ok(active.update(db).await?)
}

/// Deducts raw ingredient stock according to `inventory_consumption_rules` for `product_id` * `units_sold`.
pub async fn deduct_recipe_inventory(
    db: &DatabaseConnection,
    product_id: &str,
    units_sold: i64,
) -> Result<Vec<InventoryDeductionItem>, OperationsError> {
    if units_sold <= 0 {
        return Ok(Vec::new());
    }
    let txn = db.begin().await?;
    let rules = inventory_consumption_rules::Entity::find()
        .filter(inventory_consumption_rules::Column::ProductId.eq(product_id))
        .all(&txn)
        .await?;

    let mut results = Vec::with_capacity(rules.len());
    for rule in rules {
        let needed = rule.quantity_per_unit * units_sold;
        let item = deduct_single_inventory_item(&txn, &rule.inventory_item_id, needed).await?;
        results.push(item);
    }
    txn.commit().await?;
    Ok(results)
}

pub async fn record_waste_log(
    db: &DatabaseConnection,
    req: RecordWasteRequest,
) -> Result<waste_logs::Model, OperationsError> {
    if req.quantity <= 0 || req.unit_cost_cents < 0 {
        return Err(OperationsError::Validation("Invalid waste quantity or unit cost".into()));
    }
    let txn = db.begin().await?;
    if let Some(ref inv_id) = req.inventory_item_id {
        deduct_single_inventory_item(&txn, inv_id, req.quantity).await?;
    }

    let log = waste_logs::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        session_id: Set(req.session_id),
        actor_id: Set(req.actor_id),
        approver_id: Set(req.approver_id),
        inventory_item_id: Set(req.inventory_item_id),
        product_id: Set(req.product_id),
        quantity: Set(req.quantity),
        unit_cost_cents: Set(req.unit_cost_cents),
        reason: Set(req.reason),
        created_at: Set(req.created_at.to_rfc3339()),
    }
    .insert(&txn)
    .await?;

    txn.commit().await?;
    Ok(log)
}

async fn deduct_single_inventory_item<C: ConnectionTrait>(
    conn: &C,
    item_id: &str,
    qty: i64,
) -> Result<InventoryDeductionItem, OperationsError> {
    let res = inventory_items::Entity::update_many()
        .col_expr(
            inventory_items::Column::CurrentQty,
            Expr::col(inventory_items::Column::CurrentQty).sub(qty),
        )
        .filter(inventory_items::Column::Id.eq(item_id))
        .filter(inventory_items::Column::CurrentQty.gte(qty))
        .exec(conn)
        .await?;

    if res.rows_affected == 0 {
        return Err(OperationsError::InsufficientInventoryStock {
            item_id: item_id.to_string(),
            requested: qty,
        });
    }

    let after = inventory_items::Entity::find_by_id(item_id.to_string())
        .one(conn)
        .await?
        .ok_or_else(|| OperationsError::InventoryItemNotFound(item_id.to_string()))?;

    Ok(InventoryDeductionItem {
        inventory_item_id: item_id.to_string(),
        deducted_qty: qty,
        remaining_qty: after.current_qty,
    })
}
