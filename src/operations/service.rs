use super::error::OperationsError;
use super::models::{
    ClockInRequest, ClockOutRequest, LogWasteRequest, StaffAuthResult, TimeEntryDto,
    VerifyPinRequest, WasteLogDto,
};
use crate::entities::{inventory_items, inventory_waste_logs, staff_time_entries, staff_users};
use crate::shared::Cents;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseBackend, DatabaseConnection,
    EntityTrait, QueryFilter, Set, Statement, TransactionTrait,
};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

pub fn hash_staff_pin(pin: &str) -> String {
    let salt = Uuid::new_v4().simple().to_string();
    let digest = compute_salted_sha256(&salt, pin);
    format!("salted_sha256${salt}${digest}")
}

pub fn verify_pin_secret(stored_hash: &str, raw_pin: &str) -> bool {
    if let Some(rest) = stored_hash.strip_prefix("salted_sha256$") {
        if let Some((salt, expected_hex)) = rest.split_once('$') {
            let candidate_hex = compute_salted_sha256(salt, raw_pin);
            return candidate_hex.as_bytes().ct_eq(expected_hex.as_bytes()).into();
        }
        return false;
    }
    let legacy_candidate = format!("sha256:{raw_pin}");
    let direct_match: bool = stored_hash.as_bytes().ct_eq(raw_pin.as_bytes()).into();
    let prefixed_match: bool = stored_hash
        .as_bytes()
        .ct_eq(legacy_candidate.as_bytes())
        .into();
    direct_match || prefixed_match
}

fn compute_salted_sha256(salt: &str, pin: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(b":");
    hasher.update(pin.as_bytes());
    hex::encode(hasher.finalize())
}

pub async fn verify_staff_pin(
    db: &DatabaseConnection,
    req: VerifyPinRequest,
) -> Result<StaffAuthResult, OperationsError> {
    let users = staff_users::Entity::find()
        .filter(staff_users::Column::IsActive.eq(true))
        .all(db)
        .await?;

    let mut matched: Option<staff_users::Model> = None;
    for user in users {
        if verify_pin_secret(&user.pin_hash, &req.pin) && matched.is_none() {
            matched = Some(user);
        }
    }

    let user = matched.ok_or(OperationsError::InvalidPin)?;
    if let Some(required) = req.required_role {
        if !role_satisfies(&user.role, &required) {
            return Err(OperationsError::InsufficientRole {
                required,
                actual: user.role,
            });
        }
    }
    Ok(StaffAuthResult {
        staff_id: user.id,
        name: user.name,
        role: user.role,
    })
}

pub async fn clock_in_staff(
    db: &DatabaseConnection,
    req: ClockInRequest,
) -> Result<TimeEntryDto, OperationsError> {
    let user = staff_users::Entity::find_by_id(&req.staff_id)
        .one(db)
        .await?
        .ok_or_else(|| OperationsError::StaffNotFound(req.staff_id.clone()))?;
    if !user.is_active {
        return Err(OperationsError::StaffInactive(req.staff_id));
    }

    let open = staff_time_entries::Entity::find()
        .filter(staff_time_entries::Column::StaffId.eq(&req.staff_id))
        .filter(staff_time_entries::Column::ClockOutAt.is_null())
        .one(db)
        .await?;
    if open.is_some() {
        return Err(OperationsError::AlreadyClockedIn(req.staff_id));
    }

    let entry = staff_time_entries::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        staff_id: Set(req.staff_id),
        session_id: Set(req.session_id),
        clock_in_at: Set(req.clock_in_at.to_rfc3339()),
        clock_out_at: Set(None),
    }
    .insert(db)
    .await?;
    Ok(to_time_dto(entry))
}

pub async fn clock_out_staff(
    db: &DatabaseConnection,
    req: ClockOutRequest,
) -> Result<TimeEntryDto, OperationsError> {
    let open = staff_time_entries::Entity::find()
        .filter(staff_time_entries::Column::StaffId.eq(&req.staff_id))
        .filter(staff_time_entries::Column::ClockOutAt.is_null())
        .one(db)
        .await?
        .ok_or_else(|| OperationsError::NoOpenTimeEntry(req.staff_id))?;

    let mut active: staff_time_entries::ActiveModel = open.into();
    active.clock_out_at = Set(Some(req.clock_out_at.to_rfc3339()));
    let updated = active.update(db).await?;
    Ok(to_time_dto(updated))
}

pub async fn log_inventory_waste(
    db: &DatabaseConnection,
    req: LogWasteRequest,
) -> Result<WasteLogDto, OperationsError> {
    if req.quantity_delta <= 0 {
        return Err(OperationsError::InvalidWasteQuantity(req.quantity_delta));
    }
    let txn = db.begin().await?;
    let unit_cost =
        deduct_inventory_stock_in_tx(&txn, &req.inventory_item_id, req.quantity_delta).await?;
    let model = insert_waste_log_in_tx(&txn, req, unit_cost).await?;
    txn.commit().await?;

    Ok(WasteLogDto {
        id: model.id,
        inventory_item_id: model.inventory_item_id,
        quantity_delta: model.quantity_delta,
        reason: model.reason,
        cost_loss: Cents(model.cost_loss),
        actor_id: model.actor_id,
        created_at: model.created_at,
    })
}

async fn deduct_inventory_stock_in_tx<C: ConnectionTrait>(
    conn: &C,
    inventory_item_id: &str,
    quantity_delta: i64,
) -> Result<i64, OperationsError> {
    let inv = inventory_items::Entity::find_by_id(inventory_item_id)
        .one(conn)
        .await?
        .ok_or_else(|| OperationsError::InventoryItemNotFound(inventory_item_id.to_string()))?;

    let backend = conn.get_database_backend();
    let sql = if backend == DatabaseBackend::Sqlite {
        "UPDATE inventory_items SET current_stock = MAX(0, current_stock - $1) WHERE id = $2"
    } else {
        "UPDATE inventory_items SET current_stock = GREATEST(0, current_stock - $1) WHERE id = $2"
    };
    conn.execute(Statement::from_sql_and_values(
        backend,
        sql,
        [quantity_delta.into(), inventory_item_id.into()],
    ))
    .await?;
    Ok(inv.unit_cost)
}

async fn insert_waste_log_in_tx<C: ConnectionTrait>(
    conn: &C,
    req: LogWasteRequest,
    unit_cost: i64,
) -> Result<inventory_waste_logs::Model, OperationsError> {
    inventory_waste_logs::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        inventory_item_id: Set(req.inventory_item_id),
        quantity_delta: Set(req.quantity_delta),
        reason: Set(req.reason),
        cost_loss: Set(unit_cost * req.quantity_delta),
        actor_id: Set(req.actor_id),
        created_at: Set(req.logged_at.to_rfc3339()),
    }
    .insert(conn)
    .await
    .map_err(OperationsError::Database)
}

fn role_satisfies(actual: &str, required: &str) -> bool {
    match required.to_ascii_uppercase().as_str() {
        "BARISTA" => matches!(actual, "BARISTA" | "SUPERVISOR" | "MANAGER"),
        "SUPERVISOR" => matches!(actual, "SUPERVISOR" | "MANAGER"),
        "MANAGER" => actual == "MANAGER",
        _ => actual == required,
    }
}

fn to_time_dto(m: staff_time_entries::Model) -> TimeEntryDto {
    TimeEntryDto {
        id: m.id,
        staff_id: m.staff_id,
        session_id: m.session_id,
        clock_in_at: m.clock_in_at,
        clock_out_at: m.clock_out_at,
    }
}
