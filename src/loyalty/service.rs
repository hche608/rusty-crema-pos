use super::error::LoyaltyError;
use super::models::{
    GiftCardDto, IssueGiftCardRequest, RedeemGiftCardRequest, RefundGiftCardRequest,
    StampResultDto,
};
use crate::entities::{customers, gift_card_ledger, gift_cards};
use crate::shared::{next_chain_hash, Cents};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseBackend, DatabaseConnection,
    EntityTrait, QueryFilter, QueryOrder, Set, Statement, TransactionTrait,
};
use serde_json::json;
use uuid::Uuid;

pub async fn issue_gift_card(
    db: &DatabaseConnection,
    req: IssueGiftCardRequest,
) -> Result<GiftCardDto, LoyaltyError> {
    if req.initial_amount.0 <= 0 {
        return Err(LoyaltyError::InvalidAmount(req.initial_amount.0));
    }
    let txn = db.begin().await?;
    let dto = issue_gift_card_in_tx(&txn, req).await?;
    txn.commit().await?;
    Ok(dto)
}

pub async fn issue_gift_card_in_tx<C: ConnectionTrait>(
    conn: &C,
    req: IssueGiftCardRequest,
) -> Result<GiftCardDto, LoyaltyError> {
    if req.initial_amount.0 <= 0 {
        return Err(LoyaltyError::InvalidAmount(req.initial_amount.0));
    }
    let card_id = Uuid::new_v4().to_string();
    let model = gift_cards::ActiveModel {
        id: Set(card_id.clone()),
        card_number: Set(req.card_number),
        initial_balance: Set(req.initial_amount.0),
        current_balance: Set(req.initial_amount.0),
        status: Set("ACTIVE".to_string()),
        issued_at: Set(req.issued_at.clone()),
        expires_at: Set(req.expires_at),
    }
    .insert(conn)
    .await?;

    insert_gc_ledger(
        conn,
        &card_id,
        "ISSUE",
        req.initial_amount.0,
        req.initial_amount.0,
        req.reference_order_id.as_deref(),
        &req.actor_id,
        &req.issued_at,
    )
    .await?;
    Ok(to_dto(model))
}

pub async fn redeem_gift_card_atomic(
    db: &DatabaseConnection,
    req: RedeemGiftCardRequest,
) -> Result<GiftCardDto, LoyaltyError> {
    if req.amount.0 <= 0 {
        return Err(LoyaltyError::InvalidAmount(req.amount.0));
    }
    let txn = db.begin().await?;
    let dto = redeem_gift_card_in_tx(&txn, req).await?;
    txn.commit().await?;
    Ok(dto)
}

pub async fn redeem_gift_card_in_tx<C: ConnectionTrait>(
    conn: &C,
    req: RedeemGiftCardRequest,
) -> Result<GiftCardDto, LoyaltyError> {
    if req.amount.0 <= 0 {
        return Err(LoyaltyError::InvalidAmount(req.amount.0));
    }
    let card = gift_cards::Entity::find_by_id(&req.card_id)
        .one(conn)
        .await?
        .ok_or_else(|| LoyaltyError::CardNotFound(req.card_id.clone()))?;
    if card.status != "ACTIVE" {
        return Err(LoyaltyError::CardInactive(card.id, card.status));
    }

    let backend = conn.get_database_backend();
    let sql = "UPDATE gift_cards SET current_balance = current_balance - $1 \
               WHERE id = $2 AND status = 'ACTIVE' AND current_balance >= $1";
    let stmt = Statement::from_sql_and_values(
        backend,
        sql,
        [req.amount.0.into(), req.card_id.clone().into()],
    );
    let exec = conn.execute(stmt).await?;
    if exec.rows_affected() == 0 {
        let latest = gift_cards::Entity::find_by_id(&req.card_id).one(conn).await?;
        let avail = latest.map(|c| c.current_balance).unwrap_or(0);
        return Err(LoyaltyError::InsufficientBalance {
            card_id: req.card_id,
            available: avail,
            requested: req.amount.0,
        });
    }

    let updated = gift_cards::Entity::find_by_id(&req.card_id)
        .one(conn)
        .await?
        .ok_or_else(|| LoyaltyError::CardNotFound(req.card_id.clone()))?;
    insert_gc_ledger(
        conn,
        &updated.id,
        "REDEEM",
        -req.amount.0,
        updated.current_balance,
        Some(&req.order_id),
        &req.actor_id,
        &req.redeemed_at,
    )
    .await?;
    Ok(to_dto(updated))
}

pub async fn refund_gift_card_in_tx<C: ConnectionTrait>(
    conn: &C,
    req: RefundGiftCardRequest,
) -> Result<GiftCardDto, LoyaltyError> {
    if req.amount.0 <= 0 {
        return Err(LoyaltyError::InvalidAmount(req.amount.0));
    }
    let backend = conn.get_database_backend();
    let sql = "UPDATE gift_cards SET current_balance = current_balance + $1 WHERE id = $2";
    let stmt = Statement::from_sql_and_values(
        backend,
        sql,
        [req.amount.0.into(), req.card_id.clone().into()],
    );
    let exec = conn.execute(stmt).await?;
    if exec.rows_affected() == 0 {
        return Err(LoyaltyError::CardNotFound(req.card_id));
    }

    let updated = gift_cards::Entity::find_by_id(&req.card_id)
        .one(conn)
        .await?
        .ok_or_else(|| LoyaltyError::CardNotFound(req.card_id.clone()))?;
    insert_gc_ledger(
        conn,
        &updated.id,
        "REFUND",
        req.amount.0,
        updated.current_balance,
        Some(&req.order_id),
        &req.actor_id,
        &req.refunded_at,
    )
    .await?;
    Ok(to_dto(updated))
}

pub async fn refund_gift_card(
    db: &DatabaseConnection,
    req: RefundGiftCardRequest,
) -> Result<GiftCardDto, LoyaltyError> {
    let txn = db.begin().await?;
    let dto = refund_gift_card_in_tx(&txn, req).await?;
    txn.commit().await?;
    Ok(dto)
}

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
    let exec = conn.execute(stmt).await?;
    if exec.rows_affected() == 0 {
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
async fn insert_gc_ledger<C: ConnectionTrait>(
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

fn to_dto(m: gift_cards::Model) -> GiftCardDto {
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
