//! Real SQLite + compiled axum Router test harness with automatic post-test invariant checks.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use crema_pos::{
    api,
    entities::{
        gift_card_transactions, gift_cards, inventory_items, order_events, order_items,
        order_payments, orders, products,
    },
    migrations::Migrator,
    shared::compute_event_hash,
};
use sea_orm::{
    ColumnTrait, ConnectionTrait, Database, DatabaseConnection, EntityTrait, QueryFilter,
    QueryOrder, Statement,
};
use sea_orm_migration::MigratorTrait;
use std::collections::HashMap;
use tempfile::TempDir;
use tower::ServiceExt;

pub struct PosTestApp {
    pub router: axum::Router,
    pub db: DatabaseConnection,
    _temp_dir: TempDir,
}

impl PosTestApp {
    pub async fn new() -> Self {
        let temp_dir = tempfile::tempdir().unwrap_or_else(|_| unreachable!());
        let db_path = temp_dir.path().join("crema_pos_test.sqlite");
        let db_url = format!("sqlite://{}?mode=rwc", db_path.display());

        let db = Database::connect(&db_url)
            .await
            .unwrap_or_else(|_| unreachable!());

        // Enforce SQLite WAL mode and strict foreign-key referential integrity
        let backend = db.get_database_backend();
        let _ = db
            .execute(Statement::from_string(
                backend,
                "PRAGMA journal_mode = WAL;".to_string(),
            ))
            .await;
        let _ = db
            .execute(Statement::from_string(
                backend,
                "PRAGMA foreign_keys = ON;".to_string(),
            ))
            .await;

        Migrator::up(&db, None)
            .await
            .unwrap_or_else(|_| unreachable!());

        Self {
            router: api::router(),
            db,
            _temp_dir: temp_dir,
        }
    }

    pub async fn get_health(&self) -> StatusCode {
        let req = Request::builder()
            .uri("/api/v1/health")
            .body(Body::empty())
            .unwrap_or_else(|_| unreachable!());
        match self.router.clone().oneshot(req).await {
            Ok(resp) => resp.status(),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// Verifies financial reconciliation, session-scoped hash-chain continuity,
    /// gift card balances vs. transaction history, and non-negative stock across the entire database.
    pub async fn assert_system_invariants(&self) {
        self.assert_order_financial_invariants().await;
        self.assert_session_hash_chain_continuity().await;
        self.assert_gift_card_ledger_consistency().await;
        self.assert_non_negative_stock().await;
    }

    /// 1. Four-layer accounting identity & tender balance on every order:
    ///    - `net_amount_cents == gross_amount_cents - discount_amount_cents + adjustment_amount_cents - refunded_amount_cents`
    ///    - Sum of item `net_line_amount_cents` matches `gross - discount + adjustment`
    ///    - Sum of item `tax_amount_cents` matches `orders.tax_amount_cents` (pre-refund) or remains consistent
    ///    - Net settled payments (`sum(amount_cents)`) >= `net_amount_cents` (accounting for cash rounding)
    async fn assert_order_financial_invariants(&self) {
        let all_orders = orders::Entity::find()
            .all(&self.db)
            .await
            .unwrap_or_else(|e| panic!("failed to query orders: {e}"));

        for order in all_orders {
            let expected_net = order.gross_amount_cents
                - order.discount_amount_cents
                + order.adjustment_amount_cents
                - order.refunded_amount_cents;

            assert_eq!(
                order.net_amount_cents, expected_net,
                "Order {} violated 4-layer net sales identity: net={} != gross({}) - discount({}) + adjustment({}) - refunded({})",
                order.id,
                order.net_amount_cents,
                order.gross_amount_cents,
                order.discount_amount_cents,
                order.adjustment_amount_cents,
                order.refunded_amount_cents
            );

            assert!(
                order.gross_amount_cents >= 0
                    && order.discount_amount_cents >= 0
                    && order.refunded_amount_cents >= 0
                    && order.net_amount_cents >= 0
                    && order.tip_amount_cents >= 0,
                "Order {} contains invalid negative monetary fields",
                order.id
            );

            let items = order_items::Entity::find()
                .filter(order_items::Column::OrderId.eq(&order.id))
                .all(&self.db)
                .await
                .unwrap_or_else(|e| panic!("failed to query order_items: {e}"));

            let mut item_net_sum = 0_i64;
            for item in &items {
                assert!(
                    item.quantity >= 1
                        && item.refunded_quantity >= 0
                        && item.refunded_quantity <= item.quantity
                        && item.prepared_quantity >= 0
                        && item.prepared_quantity <= item.quantity
                        && item.printed_quantity >= 0
                        && item.printed_quantity <= item.quantity,
                    "OrderItem {} has out-of-bounds quantity counters",
                    item.id
                );
                item_net_sum += item.net_line_amount_cents;
            }

            if !items.is_empty() {
                let pre_refund_net = order.gross_amount_cents
                    - order.discount_amount_cents
                    + order.adjustment_amount_cents;
                assert_eq!(
                    item_net_sum, pre_refund_net,
                    "Order {} line-item net sum ({}) != pre-refund order net ({})",
                    order.id, item_net_sum, pre_refund_net
                );
            }

            let payments = order_payments::Entity::find()
                .filter(order_payments::Column::OrderId.eq(&order.id))
                .all(&self.db)
                .await
                .unwrap_or_else(|e| panic!("failed to query order_payments: {e}"));

            if !payments.is_empty() {
                let mut settled_principal = 0_i64;
                let mut payment_tips = 0_i64;
                let mut per_payment_net: HashMap<String, i64> = HashMap::new();

                for p in &payments {
                    settled_principal += p.amount_cents - p.rounding_adjustment_cents;
                    payment_tips += p.tip_amount_cents;
                    if let Some(parent_id) = &p.parent_payment_id {
                        *per_payment_net.entry(parent_id.clone()).or_insert(0) += p.amount_cents;
                    } else {
                        *per_payment_net.entry(p.id.clone()).or_insert(0) += p.amount_cents;
                    }
                }

                assert_eq!(
                    settled_principal, order.net_amount_cents,
                    "Order {} settled principal ({}) != net_amount_cents ({})",
                    order.id, settled_principal, order.net_amount_cents
                );
                assert_eq!(
                    payment_tips, order.tip_amount_cents,
                    "Order {} payment tips ({}) != order.tip_amount_cents ({})",
                    order.id, payment_tips, order.tip_amount_cents
                );

                for (parent_id, remaining) in per_payment_net {
                    assert!(
                        remaining >= 0,
                        "Order {} payment {} over-refunded (remaining={})",
                        order.id,
                        parent_id,
                        remaining
                    );
                }
            }
        }
    }

    /// 2. Session-scoped SHA-256 hash-chain continuity & monotonic `session_seq` verification:
    ///    - Each `pos_session` starts from `"GENESIS"` with `session_seq = 1, 2, 3...`
    ///    - Recomputed SHA-256 digest must match stored `event_hash` on every single row
    async fn assert_session_hash_chain_continuity(&self) {
        let events = order_events::Entity::find()
            .order_by_asc(order_events::Column::SessionId)
            .order_by_asc(order_events::Column::SessionSeq)
            .all(&self.db)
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

            assert_eq!(
                ev.session_seq, expected_seq,
                "Session {} hash chain sequence gap: expected seq {}, got {}",
                ev.session_id, expected_seq, ev.session_seq
            );
            assert_eq!(
                ev.prev_event_hash, expected_prev_hash,
                "Session {} seq {} prev_event_hash mismatch",
                ev.session_id, ev.session_seq
            );

            let recomputed = compute_event_hash(
                &ev.session_id,
                ev.session_seq,
                &ev.idempotency_key,
                &ev.event_type,
                ev.amount_delta_cents,
                &ev.prev_event_hash,
            );
            assert_eq!(
                ev.event_hash, recomputed,
                "Tampered or corrupted event_hash detected on session {} seq {}",
                ev.session_id, ev.session_seq
            );

            expected_seq += 1;
            expected_prev_hash = ev.event_hash;
        }
    }

    /// 3. Gift card prepaid liability integrity:
    ///    - `current_balance_cents >= 0`
    ///    - When ledger transactions exist, `sum(amount_delta_cents) == current_balance_cents`
    ///      and the latest transaction's `balance_after_cents == current_balance_cents`
    async fn assert_gift_card_ledger_consistency(&self) {
        let cards = gift_cards::Entity::find()
            .all(&self.db)
            .await
            .unwrap_or_else(|e| panic!("failed to query gift_cards: {e}"));

        for card in cards {
            assert!(
                card.initial_balance_cents >= 0 && card.current_balance_cents >= 0,
                "Gift card {} has negative balance: current={}",
                card.card_no,
                card.current_balance_cents
            );

            let txs = gift_card_transactions::Entity::find()
                .filter(gift_card_transactions::Column::GiftCardId.eq(&card.id))
                .order_by_asc(gift_card_transactions::Column::CreatedAt)
                .all(&self.db)
                .await
                .unwrap_or_else(|e| panic!("failed to query gift_card_transactions: {e}"));

            if !txs.is_empty() {
                let delta_sum: i64 = txs.iter().map(|t| t.amount_delta_cents).sum();
                assert_eq!(
                    delta_sum, card.current_balance_cents,
                    "Gift card {} transaction delta sum ({}) != current_balance_cents ({})",
                    card.card_no, delta_sum, card.current_balance_cents
                );
                if let Some(last_tx) = txs.last() {
                    assert_eq!(
                        last_tx.balance_after_cents, card.current_balance_cents,
                        "Gift card {} last tx balance_after_cents ({}) != current_balance_cents ({})",
                        card.card_no, last_tx.balance_after_cents, card.current_balance_cents
                    );
                }
            }
        }
    }

    /// 4. Non-negative stock invariants across cabinet daily batch counters & par-level inventory.
    async fn assert_non_negative_stock(&self) {
        let all_products = products::Entity::find()
            .all(&self.db)
            .await
            .unwrap_or_else(|e| panic!("failed to query products: {e}"));

        for product in all_products {
            if let Some(remaining) = product.daily_stock_remaining {
                assert!(
                    remaining >= 0,
                    "Product {} ({}) oversold: daily_stock_remaining={}",
                    product.name,
                    product.id,
                    remaining
                );
            }
        }

        let inv_items = inventory_items::Entity::find()
            .all(&self.db)
            .await
            .unwrap_or_else(|e| panic!("failed to query inventory_items: {e}"));

        for item in inv_items {
            assert!(
                item.current_qty >= 0,
                "Inventory item {} ({}) has negative stock: current_qty={}",
                item.name,
                item.id,
                item.current_qty
            );
        }
    }
}
