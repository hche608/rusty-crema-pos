//! Real SQLite + compiled axum Router test harness with automatic post-test invariant checks.

use super::invariants::{
    assert_gift_card_ledger_consistency, assert_non_negative_stock,
    assert_order_financial_invariants, assert_session_hash_chain_continuity,
};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use crema_pos::{
    api::{router_with_state, AppState},
    migrations::Migrator,
};
use sea_orm::{ConnectionTrait, Database, DatabaseConnection, Statement};
use sea_orm_migration::MigratorTrait;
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
        configure_sqlite_pragmas(&db).await;
        Migrator::up(&db, None)
            .await
            .unwrap_or_else(|_| unreachable!());

        let router = router_with_state(AppState::with_db(db.clone()));
        Self {
            router,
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

    /// Verifies financial reconciliation, hash-chain continuity, gift cards, and non-negative stock.
    pub async fn assert_system_invariants(&self) {
        assert_order_financial_invariants(&self.db).await;
        assert_session_hash_chain_continuity(&self.db).await;
        assert_gift_card_ledger_consistency(&self.db).await;
        assert_non_negative_stock(&self.db).await;
    }
}

async fn configure_sqlite_pragmas(db: &DatabaseConnection) {
    let backend = db.get_database_backend();
    for pragma in ["PRAGMA journal_mode = WAL;", "PRAGMA foreign_keys = ON;"] {
        let _ = db
            .execute(Statement::from_string(backend, pragma.to_string()))
            .await;
    }
}
