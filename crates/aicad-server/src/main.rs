use aicad_kernel::DocumentStore;
use aicad_kernel::format::FormatRegistry;
use aicad_kernel::lock::LockManager;
use aicad_server::run_server;
use std::sync::Arc;

/// In-memory режим (по умолчанию): удобно для демо и локальной разработки.
#[cfg(not(feature = "postgres"))]
async fn make_backends() -> (Arc<dyn DocumentStore>, Arc<dyn LockManager>) {
    use aicad_kernel::in_memory::InMemoryStore;
    use aicad_kernel::in_memory_lock::InMemoryLockManager;

    println!("Storage: in-memory (demo mode)");
    (
        Arc::new(InMemoryStore::default()),
        Arc::new(InMemoryLockManager::new()),
    )
}

/// PostgreSQL режим (feature = "postgres").
#[cfg(feature = "postgres")]
async fn make_backends() -> (Arc<dyn DocumentStore>, Arc<dyn LockManager>) {
    use aicad_kernel::pg_lock::PgLockManager;
    use aicad_kernel::pg_store::PgDocumentStore;
    use sqlx::PgPool;

    let db_url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set when running with --features postgres");
    let pool = PgPool::connect(&db_url)
        .await
        .expect("failed to connect to PostgreSQL");

    sqlx::migrate!("../../crates/aicad-kernel/migrations")
        .run(&pool)
        .await
        .expect("migrations failed");

    println!("Storage: PostgreSQL ({db_url})");
    (
        Arc::new(PgDocumentStore::new(pool.clone())),
        Arc::new(PgLockManager::new(pool)),
    )
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    let (store, locks) = make_backends().await;
    let formats = Arc::new(FormatRegistry::with_defaults());

    let bind = std::env::var("BIND").unwrap_or_else(|_| "127.0.0.1:8080".into());
    println!("AICAD server listening on http://{bind}");
    println!("  REST: http://{bind}/api/documents");
    println!("  WS:   ws://{bind}/ws/events");

    run_server(store, locks, formats, &bind).await
}
