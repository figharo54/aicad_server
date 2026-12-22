// crates/aicad-kernel/tests/delta.rs
use aicad_kernel::Kernel;
use aicad_kernel::in_memory::InMemoryStore;
use aicad_kernel::in_memory_lock::InMemoryLockManager;
use aicad_kernel::lock::LockOwner;
use aicad_protocol::{Connection, Document, Node};
use std::sync::Arc;
use std::time::Duration;

fn doc(pump_x: f64, tank_x: f64) -> Document {
    Document {
        format_version: 1,
        document_id: "delta-test".into(),
        title: "Delta".into(),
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

#[tokio::test]
async fn delta_changed_contains_modified_elements() {
    let store = Arc::new(InMemoryStore::default());
    let locks = Arc::new(InMemoryLockManager::new());
    let kernel = Kernel::new(store, locks, Duration::from_secs(300));
    let alice = LockOwner("alice".into());

    // 1. Первая ревизия — changed содержит все элементы (новая схема).
    let res1 = kernel
        .store_document(&doc(0.0, 100.0), alice.clone())
        .await
        .unwrap();
    assert_eq!(res1.revision, 1);
    assert!(res1.changed.contains(&"pump-1".to_string()));
    assert!(res1.changed.contains(&"tank-1".to_string()));
    assert!(res1.changed.contains(&"pipe-1".to_string()));

    // 2. Меняем только pump-1 — changed содержит pump-1.
    let res2 = kernel
        .store_document(&doc(10.0, 100.0), alice.clone())
        .await
        .unwrap();
    assert_eq!(res2.revision, 2);
    assert_eq!(res2.changed, vec!["pump-1".to_string()]);

    // 3. Меняем tank-1 — changed содержит tank-1.
    let res3 = kernel
        .store_document(&doc(10.0, 110.0), alice.clone())
        .await
        .unwrap();
    assert_eq!(res3.revision, 3);
    assert_eq!(res3.changed, vec!["tank-1".to_string()]);
}
