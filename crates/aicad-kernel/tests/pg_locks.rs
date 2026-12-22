#![cfg(feature = "postgres")]
//! E2E-тесты блокировок на реальной PostgreSQL.
//!
//! Требуют запущенный PostgreSQL и переменную окружения `TEST_DATABASE_URL`
//! (например, `postgres://aicad:aicad@localhost:5432/aicad`).
//!
//! Запуск:
//! ```powershell
//! $env:TEST_DATABASE_URL="postgres://aicad:aicad@localhost:5432/aicad"
//! cargo test -p aicad-kernel --test pg_locks --features postgres
//! ```

use aicad_kernel::lock::{LockError, LockManager, LockOwner};
use aicad_kernel::pg_lock::PgLockManager;
use aicad_kernel::pg_store::PgDocumentStore;
use aicad_kernel::{DocumentStore, Kernel};
use aicad_protocol::{Connection, Document, Node};
use sqlx::PgPool;
use std::sync::Arc;
use std::time::Duration;

async fn cleanup(pool: &PgPool, doc_id: &str) {
    let _ = sqlx::query("DELETE FROM element_locks WHERE document_id = $1")
        .bind(doc_id)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM document_revisions WHERE document_id = $1")
        .bind(doc_id)
        .execute(pool)
        .await;
}

fn sample_doc(id: &str, pump_x: f64, tank_x: f64) -> Document {
    Document {
        format_version: 1,
        document_id: id.into(),
        title: "PG test".into(),
        nodes: vec![
            Node {
                id: "pump-1".into(),
                kind: "pump".into(),
                x: pump_x,
                y: 0.0,
            },
            Node {
                id: "tank-1".into(),
                kind: "tank".into(),
                x: tank_x,
                y: 0.0,
            },
        ],
        connections: vec![Connection {
            id: "pipe-1".into(),
            from: "pump-1".into(),
            to: "tank-1".into(),
        }],
    }
}

async fn setup() -> PgPool {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL must be set");
    let pool = PgPool::connect(&url)
        .await
        .expect("failed to connect to PostgreSQL");

    // Применяем миграции (путь относительно crates/aicad-kernel)
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("migrations failed");

    pool
}

#[tokio::test]
async fn pg_element_locks_allow_parallel_edits() {
    let pool = setup().await;
    let doc_id = "pg-test-parallel";
    cleanup(&pool, doc_id).await;

    let store: Arc<dyn DocumentStore> = Arc::new(PgDocumentStore::new(pool.clone()));
    let locks: Arc<dyn LockManager> = Arc::new(PgLockManager::new(pool.clone()));
    let kernel = Kernel::new(store, locks, Duration::from_secs(300));

    let doc_id = "pg-test-parallel";
    let alice = LockOwner("alice".into());
    let bob = LockOwner("bob".into());

    // 1. Алиса загружает документ (ревизия 1)
    let rev = kernel
        .store_document(&sample_doc(doc_id, 0.0, 100.0), alice.clone())
        .await
        .expect("alice store 1");
    assert_eq!(rev.revision, 1);

    // 2. Алиса блокирует pump-1, Боб блокирует tank-1
    kernel
        .acquire_element_lock(doc_id, "pump-1", alice.clone())
        .await
        .expect("alice lock pump-1");

    kernel
        .acquire_element_lock(doc_id, "tank-1", bob.clone())
        .await
        .expect("bob lock tank-1");

    // 3. Боб пытается блокировать pump-1 (занят Алисой) → AlreadyLocked
    let err = kernel
        .acquire_element_lock(doc_id, "pump-1", bob.clone())
        .await
        .expect_err("bob lock pump-1 should fail");
    assert!(
        matches!(
            err,
            aicad_kernel::KernelError::Lock(LockError::AlreadyLocked { .. })
        ),
        "unexpected error: {err:?}"
    );

    // 4. Алиса меняет pump-1 (0 → 10), сохраняет
    let rev = kernel
        .store_document(&sample_doc(doc_id, 10.0, 100.0), alice.clone())
        .await
        .expect("alice store 2");
    assert_eq!(rev.revision, 2);

    // 5. Боб меняет tank-1 (100 → 110), сохраняет
    let rev = kernel
        .store_document(&sample_doc(doc_id, 10.0, 110.0), bob.clone())
        .await
        .expect("bob store 3");
    assert_eq!(rev.revision, 3);

    // 6. Боб пытается изменить pump-1 (занят Алисой) → 409/NotOwner
    let err = kernel
        .store_document(&sample_doc(doc_id, 999.0, 110.0), bob.clone())
        .await
        .expect_err("bob edit pump-1 should fail");
    assert!(
        matches!(
            err,
            aicad_kernel::KernelError::Lock(LockError::NotOwner { .. })
        ),
        "unexpected error: {err:?}"
    );

    cleanup(&pool, doc_id).await;
}

#[tokio::test]
async fn pg_document_lock_blocks_others() {
    let pool = setup().await;
    let doc_id = "pg-test-doc-lock";
    cleanup(&pool, doc_id).await;

    let store: Arc<dyn DocumentStore> = Arc::new(PgDocumentStore::new(pool.clone()));
    let locks: Arc<dyn LockManager> = Arc::new(PgLockManager::new(pool.clone()));
    let kernel = Kernel::new(store, locks, Duration::from_secs(300));

    let doc_id = "pg-test-doc-lock";
    let alice = LockOwner("alice".into());
    let bob = LockOwner("bob".into());

    // 1. Алиса загружает документ
    kernel
        .store_document(&sample_doc(doc_id, 0.0, 100.0), alice.clone())
        .await
        .expect("alice store 1");

    // 2. Алиса берёт блокировку документа
    kernel
        .acquire_lock(doc_id, alice.clone())
        .await
        .expect("alice lock doc");

    // 3. Боб пытается взять блокировку документа → AlreadyLocked
    let err = kernel
        .acquire_lock(doc_id, bob.clone())
        .await
        .expect_err("bob lock doc should fail");
    assert!(
        matches!(
            err,
            aicad_kernel::KernelError::Lock(LockError::AlreadyLocked { .. })
        ),
        "unexpected error: {err:?}"
    );

    // 4. Боб пытается сохранить — документ заблокирован Алисой → NotOwner
    let err = kernel
        .store_document(&sample_doc(doc_id, 0.0, 100.0), bob.clone())
        .await
        .expect_err("bob store should fail");
    assert!(
        matches!(
            err,
            aicad_kernel::KernelError::Lock(LockError::NotOwner { .. })
        ),
        "unexpected error: {err:?}"
    );

    // 5. Алиса сохраняет — она владелец блокировки
    let rev = kernel
        .store_document(&sample_doc(doc_id, 5.0, 100.0), alice.clone())
        .await
        .expect("alice store 2");
    assert_eq!(rev.revision, 2);

    cleanup(&pool, doc_id).await;
}
