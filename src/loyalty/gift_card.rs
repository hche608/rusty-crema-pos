use super::error::LoyaltyError;
use super::models::{
    GiftCardDto, IssueGiftCardRequest, RedeemGiftCardRequest, RefundGiftCardRequest,
};
use super::service::{insert_gc_ledger, to_dto};
use crate::entities::gift_cards;
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, DatabaseConnection, EntityTrait, Set, Statement,
    TransactionTrait,
};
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

    let sql = "UPDATE gift_cards SET current_balance = current_balance - $1 \
               WHERE id = $2 AND status = 'ACTIVE' AND current_balance >= $1";
    let stmt = Statement::from_sql_and_values(
        conn.get_database_backend(),
        sql,
        [req.amount.0.into(), req.card_id.clone().into()],
    );
    if conn.execute(stmt).await?.rows_affected() == 0 {
        let avail = gift_cards::Entity::find_by_id(&req.card_id)
            .one(conn)
            .await?
            .map(|c| c.current_balance)
            .unwrap_or(0);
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
    let sql = "UPDATE gift_cards SET current_balance = current_balance + $1 WHERE id = $2";
    let stmt = Statement::from_sql_and_values(
        conn.get_database_backend(),
        sql,
        [req.amount.0.into(), req.card_id.clone().into()],
    );
    if conn.execute(stmt).await?.rows_affected() == 0 {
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
