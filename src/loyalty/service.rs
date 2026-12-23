use super::{
    error::LoyaltyError,
    models::{
        CustomerStampStatus, GiftCardLedgerResult, IssueGiftCardRequest, RedeemGiftCardRequest,
        RefundGiftCardRequest, StampAdjustmentRequest,
    },
};
use crate::entities::{customers, gift_card_transactions, gift_cards};
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection,
    EntityTrait, PaginatorTrait, QueryFilter, Set, TransactionTrait,
};
use uuid::Uuid;

/// Issues a prepaid gift card (`Deferred Liability`, excluded from `net_sales`) and records `ISSUE`.
pub async fn issue_gift_card(
    db: &DatabaseConnection,
    req: IssueGiftCardRequest,
) -> Result<GiftCardLedgerResult, LoyaltyError> {
    let initial = req.initial_amount.as_i64();
    if initial <= 0 {
        return Err(LoyaltyError::Validation("Gift card initial amount must be positive".into()));
    }

    let txn = db.begin().await?;
    let dup = gift_cards::Entity::find()
        .filter(gift_cards::Column::CardNo.eq(&req.card_no))
        .count(&txn)
        .await?;
    if dup > 0 {
        return Err(LoyaltyError::GiftCardAlreadyExists(req.card_no));
    }

    let card_id = Uuid::now_v7().to_string();
    let created_iso = req.issued_at.to_rfc3339();
    let card = gift_cards::ActiveModel {
        id: Set(card_id.clone()),
        card_no: Set(req.card_no),
        initial_balance_cents: Set(initial),
        current_balance_cents: Set(initial),
        status: Set("ACTIVE".into()),
        expires_at: Set(req.expires_at.map(|dt| dt.to_rfc3339())),
        created_at: Set(created_iso.clone()),
    }
    .insert(&txn)
    .await?;

    let tx = append_gc_tx(&txn, &card_id, None, "ISSUE", initial, initial, &created_iso).await?;
    txn.commit().await?;
    Ok(GiftCardLedgerResult { card, transaction: tx })
}

/// Atomically deducts `req.amount` from an `ACTIVE` gift card via conditional SQL `UPDATE`.
pub async fn redeem_gift_card_atomic(
    db: &DatabaseConnection,
    req: RedeemGiftCardRequest,
) -> Result<GiftCardLedgerResult, LoyaltyError> {
    let amount = req.amount.as_i64();
    if amount <= 0 {
        return Err(LoyaltyError::Validation("Redemption amount must be positive".into()));
    }

    let txn = db.begin().await?;
    let card = load_card_by_no(&txn, &req.card_no).await?;
    if card.status != "ACTIVE" {
        return Err(LoyaltyError::GiftCardInactive(req.card_no, card.status));
    }

    let res = gift_cards::Entity::update_many()
        .col_expr(
            gift_cards::Column::CurrentBalanceCents,
            Expr::col(gift_cards::Column::CurrentBalanceCents).sub(amount),
        )
        .filter(gift_cards::Column::Id.eq(&card.id))
        .filter(gift_cards::Column::Status.eq("ACTIVE"))
        .filter(gift_cards::Column::CurrentBalanceCents.gte(amount))
        .exec(&txn)
        .await?;

    if res.rows_affected == 0 {
        return Err(LoyaltyError::InsufficientGiftCardBalance {
            card_no: req.card_no,
            requested: amount,
        });
    }

    let updated = load_card_by_no(&txn, &req.card_no).await?;
    let ts_iso = req.redeemed_at.to_rfc3339();
    let tx = append_gc_tx(
        &txn,
        &updated.id,
        Some(req.order_id),
        "REDEEM",
        -amount,
        updated.current_balance_cents,
        &ts_iso,
    )
    .await?;
    txn.commit().await?;
    Ok(GiftCardLedgerResult { card: updated, transaction: tx })
}

/// Credits an original-tender refund back onto a gift card and appends a `REFUND` ledger entry.
pub async fn refund_to_gift_card(
    db: &DatabaseConnection,
    req: RefundGiftCardRequest,
) -> Result<GiftCardLedgerResult, LoyaltyError> {
    let amount = req.amount.as_i64();
    if amount <= 0 {
        return Err(LoyaltyError::Validation("Refund amount must be positive".into()));
    }

    let txn = db.begin().await?;
    let card = load_card_by_no(&txn, &req.card_no).await?;
    let new_balance = card.current_balance_cents + amount;
    let card_id = card.id.clone();

    let mut active: gift_cards::ActiveModel = card.into();
    active.current_balance_cents = Set(new_balance);
    if new_balance > 0 {
        active.status = Set("ACTIVE".into());
    }
    let updated = active.update(&txn).await?;

    let ts_iso = req.refunded_at.to_rfc3339();
    let tx = append_gc_tx(
        &txn,
        &card_id,
        Some(req.order_id),
        "REFUND",
        amount,
        new_balance,
        &ts_iso,
    )
    .await?;
    txn.commit().await?;
    Ok(GiftCardLedgerResult { card: updated, transaction: tx })
}

/// Accrues (`stamp_delta > 0`) or claws back / redeems (`stamp_delta < 0`) customer stamps.
pub async fn adjust_customer_stamps(
    db: &DatabaseConnection,
    req: StampAdjustmentRequest,
) -> Result<CustomerStampStatus, LoyaltyError> {
    let customer = customers::Entity::find_by_id(req.customer_id.clone())
        .one(db)
        .await?
        .ok_or_else(|| LoyaltyError::CustomerNotFound(req.customer_id.clone()))?;

    let next_stamps = customer.stamp_balance + req.stamp_delta;
    if next_stamps < 0 {
        return Err(LoyaltyError::InsufficientStamps {
            customer_id: req.customer_id,
            requested: -req.stamp_delta,
        });
    }

    let next_orders = customer.total_orders + i64::from(req.increment_orders);
    let phone_or_code = customer.phone_or_code.clone();
    let mut active: customers::ActiveModel = customer.into();
    active.stamp_balance = Set(next_stamps);
    active.total_orders = Set(next_orders);
    active.update(db).await?;

    Ok(CustomerStampStatus {
        customer_id: req.customer_id,
        phone_or_code,
        stamp_balance: next_stamps,
        total_orders: next_orders,
    })
}

async fn load_card_by_no<C: ConnectionTrait>(
    conn: &C,
    card_no: &str,
) -> Result<gift_cards::Model, LoyaltyError> {
    gift_cards::Entity::find()
        .filter(gift_cards::Column::CardNo.eq(card_no))
        .one(conn)
        .await?
        .ok_or_else(|| LoyaltyError::GiftCardNotFound(card_no.to_string()))
}

async fn append_gc_tx<C: ConnectionTrait>(
    conn: &C,
    card_id: &str,
    order_id: Option<String>,
    tx_type: &str,
    delta: i64,
    balance_after: i64,
    created_at: &str,
) -> Result<gift_card_transactions::Model, LoyaltyError> {
    Ok(gift_card_transactions::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        gift_card_id: Set(card_id.to_string()),
        order_id: Set(order_id),
        tx_type: Set(tx_type.to_string()),
        amount_delta_cents: Set(delta),
        balance_after_cents: Set(balance_after),
        created_at: Set(created_at.to_string()),
    }
    .insert(conn)
    .await?)
}
