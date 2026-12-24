use super::error::OrderError;
use super::models::UpsertParkedCartRequest;
use crate::entities::parked_carts;
use sea_orm::{ActiveModelTrait, ConnectionTrait, DatabaseConnection, EntityTrait, Set, Statement};
use uuid::Uuid;

pub async fn upsert_parked_cart(
    db: &DatabaseConnection,
    req: UpsertParkedCartRequest,
) -> Result<(String, i64), OrderError> {
    let now = req.updated_at.to_rfc3339();
    if let Some(id) = req.cart_id {
        let existing = parked_carts::Entity::find_by_id(&id)
            .one(db)
            .await?
            .ok_or_else(|| OrderError::ParkedCartNotFound(id.clone()))?;
        if existing.status != "ACTIVE" {
            return Err(OrderError::ParkedCartNotFound(id));
        }
        let expected = req.expected_version.unwrap_or(existing.version);
        if existing.version != expected {
            return Err(OrderError::ParkedCartVersionConflict(id));
        }
        let next_ver = existing.version + 1;
        let sql = "UPDATE parked_carts SET cart_tag = $1, items_json = $2, subtotal = $3, \
                   version = $4, updated_at = $5 WHERE id = $6 AND version = $7 AND status = 'ACTIVE'";
        let exec = db
            .execute(Statement::from_sql_and_values(
                db.get_database_backend(),
                sql,
                [
                    req.cart_tag.into(),
                    req.items_json.into(),
                    req.subtotal.0.into(),
                    next_ver.into(),
                    now.into(),
                    id.clone().into(),
                    expected.into(),
                ],
            ))
            .await?;
        if exec.rows_affected() == 0 {
            return Err(OrderError::ParkedCartVersionConflict(id));
        }
        return Ok((id, next_ver));
    }

    let id = Uuid::new_v4().to_string();
    parked_carts::ActiveModel {
        id: Set(id.clone()),
        session_id: Set(req.session_id),
        cart_tag: Set(req.cart_tag),
        items_json: Set(req.items_json),
        subtotal: Set(req.subtotal.0),
        version: Set(1),
        status: Set("ACTIVE".to_string()),
        created_at: Set(now.clone()),
        updated_at: Set(now),
    }
    .insert(db)
    .await?;
    Ok((id, 1))
}
