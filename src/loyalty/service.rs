use super::error::LoyaltyError;
use super::models::{GiftCardDto, StampResultDto};
use crate::entities::{customers, gift_card_ledger, gift_cards};
use crate::shared::{next_chain_hash, Cents};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseBackend, DatabaseConnection,
    EntityTrait, QueryFilter, QueryOrder, Set, Statement, TransactionTrait,
};
use serde_json::json;
use uuid::Uuid;

pub async fn adjust_customer_stamps(
    db: &DatabaseConnection,
    customer_id: &str,
    delta: i64,
) -> Result<StampResultDto, LoyaltyError> {
    let txn = db.begin().await?;
    let dto = adjust_customer_stamps_in_tx(&txn, customer_id, delta).await?;
    txn.commit().await?;
    Ok(dto)
}

pub async fn adjust_customer_stamps_in_tx<C: ConnectionTrait>(
    conn: &C,
    customer_id: &str,
    delta: i64,
) -> Result<StampResultDto, LoyaltyError> {
    let backend = conn.get_database_backend();
    let sql = if backend == DatabaseBackend::Sqlite {
        "UPDATE customers SET stamp_balance = MAX(0, stamp_balance + $1) WHERE id = $2"
    } else {
        "UPDATE customers SET stamp_balance = GREATEST(0, stamp_balance + $1) WHERE id = $2"
    };
    let stmt = Statement::from_sql_and_values(backend, sql, [delta.into(), customer_id.into()]);
    if conn.execute(stmt).await?.rows_affected() == 0 {
        return Err(LoyaltyError::CustomerNotFound(customer_id.to_string()));
    }
    let updated = customers::Entity::find_by_id(customer_id)
        .one(conn)
        .await?
        .ok_or_else(|| LoyaltyError::CustomerNotFound(customer_id.to_string()))?;
    Ok(StampResultDto {
        customer_id: updated.id,
        stamp_balance: updated.stamp_balance,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn insert_gc_ledger<C: ConnectionTrait>(
    conn: &C,
    gift_card_id: &str,
    entry_type: &str,
    delta_amount: i64,
    balance_after: i64,
    reference_order_id: Option<&str>,
    actor_id: &str,
    created_at: &str,
) -> Result<(), LoyaltyError> {
    let last = gift_card_ledger::Entity::find()
        .filter(gift_card_ledger::Column::GiftCardId.eq(gift_card_id))
        .order_by_desc(gift_card_ledger::Column::CreatedAt)
        .order_by_desc(gift_card_ledger::Column::Id)
        .one(conn)
        .await?;
    let prev_hash = last.as_ref().map(|r| r.entry_hash.as_str());
    let payload = json!({
        "gift_card_id": gift_card_id,
        "entry_type": entry_type,
        "delta_amount": delta_amount,
        "balance_after": balance_after,
        "reference_order_id": reference_order_id,
        "actor_id": actor_id,
    })
    .to_string();
    let entry_hash = next_chain_hash(prev_hash, &payload);

    gift_card_ledger::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        gift_card_id: Set(gift_card_id.to_string()),
        entry_type: Set(entry_type.to_string()),
        delta_amount: Set(delta_amount),
        balance_after: Set(balance_after),
        reference_order_id: Set(reference_order_id.map(str::to_string)),
        actor_id: Set(actor_id.to_string()),
        prev_hash: Set(last.map(|r| r.entry_hash)),
        entry_hash: Set(entry_hash),
        created_at: Set(created_at.to_string()),
    }
    .insert(conn)
    .await?;
    Ok(())
}

pub(super) fn to_dto(m: gift_cards::Model) -> GiftCardDto {
    GiftCardDto {
        id: m.id,
        card_number: m.card_number,
        initial_balance: Cents(m.initial_balance),
        current_balance: Cents(m.current_balance),
        status: m.status,
        issued_at: m.issued_at,
        expires_at: m.expires_at,
    }
}
