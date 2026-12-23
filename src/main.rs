use crema_pos::{
    api::{router_with_state, AppState},
    migrations::Migrator,
};
use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseBackend, DatabaseConnection, DbErr,
    Statement,
};
use sea_orm_migration::MigratorTrait;
use std::{env, net::SocketAddr, time::Duration};
use tokio::{net::TcpListener, signal};
use tracing_subscriber::{fmt, EnvFilter};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();

    let db_url = env::var("DATABASE_URL")
        .unwrap_or_else(|_| "sqlite://crema_pos.sqlite?mode=rwc".to_string());
    let bind_addr = resolve_bind_addr()?;

    let db = connect_and_migrate(&db_url).await?;
    let app = router_with_state(AppState::with_db(db.clone()));

    let listener = TcpListener::bind(bind_addr).await?;
    tracing::info!(%bind_addr, "CremaPOS HTTP server listening");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    db.close().await?;
    tracing::info!("CremaPOS HTTP server shut down cleanly");
    Ok(())
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("crema_pos=info,tower_http=info"));
    fmt().with_env_filter(filter).init();
}

fn resolve_bind_addr() -> Result<SocketAddr, std::net::AddrParseError> {
    let raw = env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string());
    raw.parse()
}

async fn connect_and_migrate(db_url: &str) -> Result<DatabaseConnection, DbErr> {
    let mut opts = ConnectOptions::new(db_url.to_string());
    opts.max_connections(16)
        .min_connections(1)
        .connect_timeout(Duration::from_secs(10))
        .sqlx_logging(false);

    let db = Database::connect(opts).await?;
    configure_sqlite_pragmas(&db).await?;
    Migrator::up(&db, None).await?;
    Ok(db)
}

async fn configure_sqlite_pragmas(db: &DatabaseConnection) -> Result<(), DbErr> {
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

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sigterm) =
            signal::unix::signal(signal::unix::SignalKind::terminate())
        {
            sigterm.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => tracing::info!("Received SIGINT (Ctrl+C), draining connections"),
        () = terminate => tracing::info!("Received SIGTERM, draining connections"),
    }
}
