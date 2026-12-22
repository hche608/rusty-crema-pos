//! Database-level financial, cryptographic, gift-card, and inventory invariant verifiers.

use crema_pos::{
    entities::{
        gift_card_transactions, gift_cards, inventory_items, order_events, order_items,
        order_payments, orders, products,
    },
    shared::compute_event_hash,
};
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder};
use std::collections::HashMap;

pub async fn assert_order_financial_invariants(db: &DatabaseConnection) {
    let all_orders = orders::Entity::find()
        .all(db)
        .await
        .unwrap_or_else(|e| panic!("failed to query orders: {e}"));

    for order in all_orders {
        verify_single_order_header(&order);
        verify_order_items_consistency(db, &order).await;
        verify_order_payments_balance(db, &order).await;
    }
}

fn verify_single_order_header(order: &orders::Model) {
    let expected_net = order.gross_amount_cents
        - order.discount_amount_cents
        + order.adjustment_amount_cents
        - order.refunded_amount_cents;

    assert_eq!(
        order.net_amount_cents, expected_net,
        "Order {} violated 4-layer net sales identity",
        order.id
    );
    assert!(
        order.gross_amount_cents >= 0
            && order.discount_amount_cents >= 0
            && order.refunded_amount_cents >= 0
            && order.net_amount_cents >= 0
            && order.tip_amount_cents >= 0,
        "Order {} has negative monetary fields",
        order.id
    );
}

async fn verify_order_items_consistency(db: &DatabaseConnection, order: &orders::Model) {
    let items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.eq(&order.id))
        .all(db)
        .await
        .unwrap_or_else(|e| panic!("failed to query order_items: {e}"));

    if items.is_empty() {
        return;
    }

    let mut item_net_sum = 0_i64;
    for item in &items {
        assert!(
            item.quantity >= 1
                && (0..=item.quantity).contains(&item.refunded_quantity)
                && (0..=item.quantity).contains(&item.prepared_quantity)
                && (0..=item.quantity).contains(&item.printed_quantity),
            "OrderItem {} has out-of-bounds counters",
            item.id
        );
        item_net_sum += item.net_line_amount_cents;
    }

    let pre_refund_net =
        order.gross_amount_cents - order.discount_amount_cents + order.adjustment_amount_cents;
    assert_eq!(item_net_sum, pre_refund_net);
}

async fn verify_order_payments_balance(db: &DatabaseConnection, order: &orders::Model) {
    let payments = order_payments::Entity::find()
        .filter(order_payments::Column::OrderId.eq(&order.id))
        .all(db)
        .await
        .unwrap_or_else(|e| panic!("failed to query order_payments: {e}"));

    if payments.is_empty() {
        return;
    }

    let mut settled_principal = 0_i64;
    let mut payment_tips = 0_i64;
    let mut per_payment_net: HashMap<String, i64> = HashMap::new();

    for p in &payments {
        settled_principal += p.amount_cents - p.rounding_adjustment_cents;
        payment_tips += p.tip_amount_cents;
        let key = p.parent_payment_id.clone().unwrap_or_else(|| p.id.clone());
        *per_payment_net.entry(key).or_insert(0) += p.amount_cents;
    }

    assert_eq!(settled_principal, order.net_amount_cents);
    assert_eq!(payment_tips, order.tip_amount_cents);
    assert!(per_payment_net.values().all(|&rem| rem >= 0));
}

pub async fn assert_session_hash_chain_continuity(db: &DatabaseConnection) {
    let events = order_events::Entity::find()
        .order_by_asc(order_events::Column::SessionId)
        .order_by_asc(order_events::Column::SessionSeq)
        .all(db)
        .await
        .unwrap_or_else(|e| panic!("failed to query order_events: {e}"));

    let mut current_session: Option<String> = None;
    let mut expected_seq = 1_i64;
    let mut expected_prev_hash = "GENESIS".to_string();

    for ev in events {
        if current_session.as_deref() != Some(ev.session_id.as_str()) {
            current_session = Some(ev.session_id.clone());
            expected_seq = 1;
            expected_prev_hash = "GENESIS".to_string();
        }
        assert_eq!(ev.session_seq, expected_seq);
        assert_eq!(ev.prev_event_hash, expected_prev_hash);

        let recomputed = compute_event_hash(
            &ev.session_id,
            ev.session_seq,
            &ev.idempotency_key,
            &ev.event_type,
            ev.amount_delta_cents,
            &ev.prev_event_hash,
        );
        assert_eq!(ev.event_hash, recomputed);
        expected_seq += 1;
        expected_prev_hash = ev.event_hash;
    }
}

pub async fn assert_gift_card_ledger_consistency(db: &DatabaseConnection) {
    let cards = gift_cards::Entity::find()
        .all(db)
        .await
        .unwrap_or_else(|e| panic!("failed to query gift_cards: {e}"));

    for card in cards {
        assert!(card.initial_balance_cents >= 0 && card.current_balance_cents >= 0);
        let txs = gift_card_transactions::Entity::find()
            .filter(gift_card_transactions::Column::GiftCardId.eq(&card.id))
            .order_by_asc(gift_card_transactions::Column::CreatedAt)
            .all(db)
            .await
            .unwrap_or_else(|e| panic!("failed to query gift_card_transactions: {e}"));

        if let Some(last_tx) = txs.last() {
            let delta_sum: i64 = txs.iter().map(|t| t.amount_delta_cents).sum();
            assert_eq!(delta_sum, card.current_balance_cents);
            assert_eq!(last_tx.balance_after_cents, card.current_balance_cents);
        }
    }
}

pub async fn assert_non_negative_stock(db: &DatabaseConnection) {
    for p in products::Entity::find().all(db).await.unwrap_or_default() {
        if let Some(rem) = p.daily_stock_remaining {
            assert!(rem >= 0, "Product {} oversold", p.name);
        }
    }
    for item in inventory_items::Entity::find()
        .all(db)
        .await
        .unwrap_or_default()
    {
        assert!(item.current_qty >= 0, "Inventory {} negative", item.name);
    }
}
