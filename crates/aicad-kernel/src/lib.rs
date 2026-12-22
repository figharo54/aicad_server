pub mod format;
pub mod in_memory;
pub mod in_memory_lock;
pub mod lock;

#[cfg(feature = "postgres")]
pub mod pg_lock;
#[cfg(feature = "postgres")]
pub mod pg_store;

use aicad_graph::check_connections;
use aicad_protocol::Document;
use async_trait::async_trait;
use lock::{LockError, LockManager, LockOwner};
use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

#[async_trait]
pub trait DocumentStore: Send + Sync {
    async fn store(&self, doc: &Document) -> Result<i64, StoreError>;
    async fn load(&self, document_id: &str) -> Result<Option<(i64, Document)>, StoreError>;
}

#[derive(Debug)]
pub enum StoreError {
    Backend(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Backend(m) => write!(f, "storage error: {m}"),
        }
    }
}

impl std::error::Error for StoreError {}

#[derive(Debug)]
pub struct ValidationError {
    pub diagnostics: aicad_graph::GraphDiagnostics,
}

#[derive(Debug)]
pub enum KernelError {
    Validation(ValidationError),
    Storage(StoreError),
    Lock(LockError),
}

impl From<StoreError> for KernelError {
    fn from(e: StoreError) -> Self {
        Self::Storage(e)
    }
}

impl From<LockError> for KernelError {
    fn from(e: LockError) -> Self {
        Self::Lock(e)
    }
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation(_) => write!(f, "document validation failed"),
            Self::Storage(e) => write!(f, "storage failure: {e}"),
            Self::Lock(e) => write!(f, "lock failure: {e}"),
        }
    }
}

impl std::error::Error for KernelError {}

pub struct Kernel {
    store: Arc<dyn DocumentStore>,
    locks: Arc<dyn LockManager>,
    default_ttl: Duration,
}

impl Kernel {
    pub fn new(
        store: Arc<dyn DocumentStore>,
        locks: Arc<dyn LockManager>,
        default_ttl: Duration,
    ) -> Self {
        Self {
            store,
            locks,
            default_ttl,
        }
    }

    pub async fn acquire_lock(
        &self,
        document_id: &str,
        owner: LockOwner,
    ) -> Result<(), KernelError> {
        self.locks
            .acquire(document_id, owner, self.default_ttl)
            .await?;
        Ok(())
    }

    pub async fn release_lock(
        &self,
        document_id: &str,
        owner: LockOwner,
    ) -> Result<(), KernelError> {
        self.locks.release(document_id, owner).await?;
        Ok(())
    }

    pub async fn load_document(&self, id: &str) -> Result<Option<(i64, Document)>, KernelError> {
        Ok(self.store.load(id).await?)
    }

    pub async fn store_document(
        &self,
        doc: &Document,
        owner: LockOwner,
    ) -> Result<StoreResult, KernelError> {
        // 1. Валидация графа
        let diags = check_connections(doc);
        if !diags.is_empty() {
            return Err(KernelError::Validation(ValidationError {
                diagnostics: diags,
            }));
        }

        // 2. Проверка блокировки документа
        //    Документ не блокируется автоматически: блокировки только явные
        //    (через acquire_lock или acquire_element_lock). Если документ
        //    заблокирован другим владельцем — отказ. Если не заблокирован —
        //    проверяем только изменённые элементы (ниже).
        let current = self.locks.owner(&doc.document_id).await?;
        match &current {
            Some(who) if who == &owner => {}
            Some(who) => {
                return Err(LockError::NotOwner {
                    current: who.clone(),
                }
                .into());
            }
            None => {}
        }

        // 3. Проверка блокировок изменённых элементов
        let previous = self.store.load(&doc.document_id).await?;
        let changed = changed_elements(previous.as_ref().map(|(_, d)| d), doc);
        for element_id in &changed {
            if let Some(lock_owner) = self
                .locks
                .element_owner(&doc.document_id, element_id)
                .await?
                && lock_owner != owner
            {
                return Err(LockError::NotOwner {
                    current: lock_owner,
                }
                .into());
            }
        }

        // 3.5. JSON Patch (diff предыдущей ревизии и новой) — вставить здесь.
        let patch: json_patch::Patch = if let Some((_, prev_doc)) = &previous {
            let prev = serde_json::to_value(prev_doc).unwrap_or_default();
            let next = serde_json::to_value(doc).unwrap_or_default();
            json_patch::diff(&prev, &next)
        } else {
            json_patch::Patch(Vec::new())
        };

        // 4. Сохранение
        let rev = self.store.store(doc).await?;
        if current.is_some() {
            self.locks
                .renew(&doc.document_id, owner, self.default_ttl)
                .await?;
        }
        Ok(StoreResult {
            revision: rev,
            changed: changed.into_iter().collect(),
            patch: serde_json::to_value(&patch).unwrap_or_default(),
        })
    }

    pub async fn acquire_element_lock(
        &self,
        document_id: &str,
        element_id: &str,
        owner: LockOwner,
    ) -> Result<(), KernelError> {
        self.locks
            .acquire_element(document_id, element_id, owner, self.default_ttl)
            .await?;
        Ok(())
    }

    pub async fn release_element_lock(
        &self,
        document_id: &str,
        element_id: &str,
        owner: LockOwner,
    ) -> Result<(), KernelError> {
        self.locks
            .release_element(document_id, element_id, owner)
            .await?;
        Ok(())
    }
}

#[derive(Debug)]
pub struct StoreResult {
    pub revision: i64,
    pub changed: Vec<String>,
    pub patch: serde_json::Value,
}
fn changed_elements(prev: Option<&Document>, next: &Document) -> HashSet<String> {
    let prev_nodes: HashSet<&str> = prev
        .map(|d| d.nodes.iter().map(|n| n.id.as_str()).collect())
        .unwrap_or_default();
    let prev_conns: HashSet<&str> = prev
        .map(|d| d.connections.iter().map(|c| c.id.as_str()).collect())
        .unwrap_or_default();

    let mut changed = HashSet::new();

    for node in &next.nodes {
        let prev_node = prev.and_then(|d| d.nodes.iter().find(|n| n.id == node.id));
        let is_changed = match prev_node {
            Some(p) => p.kind != node.kind || p.x != node.x || p.y != node.y,
            None => true,
        };
        if is_changed {
            changed.insert(node.id.clone());
        }
    }
    for id in prev_nodes {
        if !next.nodes.iter().any(|n| n.id == id) {
            changed.insert(id.to_string());
        }
    }

    for conn in &next.connections {
        let prev_conn = prev.and_then(|d| d.connections.iter().find(|c| c.id == conn.id));
        let is_changed = match prev_conn {
            Some(p) => p.from != conn.from || p.to != conn.to,
            None => true,
        };
        if is_changed {
            changed.insert(conn.id.clone());
        }
    }
    for id in prev_conns {
        if !next.connections.iter().any(|c| c.id == id) {
            changed.insert(id.to_string());
        }
    }

    changed
}
