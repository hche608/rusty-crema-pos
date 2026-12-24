//! Binary entrypoint for `crema-pos` HTTP API server and embedded SPA host.

use crema_pos::api::{router_with_state, AppState};
use crema_pos::hardware::NoopPrinter;
use crema_pos::migrations::{Migrator, MigratorTrait};
use sea_orm::{ConnectOptions, ConnectionTrait, Database, DatabaseBackend, DatabaseConnection, DbErr, Statement};
use std::sync::Arc;
use std::time::Duration;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();

    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "sqlite:./crema_pos.db?mode=rwc".to_string());
    let bind_addr =
        std::env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string());

    let db = connect_and_migrate(&db_url).await?;
    let state = AppState {
        db,
        printer: Arc::new(NoopPrinter),
    };

    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    tracing::info!(%bind_addr, "crema-pos server listening");
    axum::serve(listener, router_with_state(state)).await?;
    Ok(())
}

async fn connect_and_migrate(db_url: &str) -> Result<DatabaseConnection, DbErr> {
    let mut opts = ConnectOptions::new(db_url.to_string());
    let max_conns = if db_url.starts_with("sqlite:") { 2 } else { 16 };
    opts.max_connections(max_conns)
        .min_connections(1)
        .connect_timeout(Duration::from_secs(10))
        .acquire_timeout(Duration::from_secs(10))
        .sqlx_logging(false);

    let db = Database::connect(opts).await?;
    apply_sqlite_pragmas(&db).await?;
    Migrator::up(&db, None).await?;
    Ok(db)
}

async fn apply_sqlite_pragmas(db: &DatabaseConnection) -> Result<(), DbErr> {
    if db.get_database_backend() != DatabaseBackend::Sqlite {
        return Ok(());
    }
    for pragma in [
        "PRAGMA journal_mode = WAL;",
        "PRAGMA synchronous = NORMAL;",
        "PRAGMA foreign_keys = ON;",
        "PRAGMA busy_timeout = 5000;",
    ] {
        db.execute(Statement::from_string(
            DatabaseBackend::Sqlite,
            pragma.to_string(),
        ))
        .await?;
    }
    Ok(())
}

fn init_tracing() {
    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "crema_pos=info,tower_http=info".into());
    tracing_subscriber::registry()
        .with(env_filter)
        .with(tracing_subscriber::fmt::layer().json())
        .init();
}
