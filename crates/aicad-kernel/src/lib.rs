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

    pub async fn store_document(
        &self,
        doc: &Document,
        owner: LockOwner,
    ) -> Result<i64, KernelError> {
        let diags = check_connections(doc);
        if !diags.is_empty() {
            return Err(KernelError::Validation(ValidationError {
                diagnostics: diags,
            }));
        }

        let current = self.locks.owner(&doc.document_id).await?;
        match current {
            Some(who) if who == owner => {}
            Some(who) => return Err(LockError::NotOwner { current: who }.into()),
            None => {
                self.locks
                    .acquire(&doc.document_id, owner.clone(), self.default_ttl)
                    .await?;
            }
        }

        let rev = self.store.store(doc).await?;
        self.locks
            .renew(&doc.document_id, owner, self.default_ttl)
            .await?;
        Ok(rev)
    }

    pub async fn load_document(&self, id: &str) -> Result<Option<(i64, Document)>, KernelError> {
        Ok(self.store.load(id).await?)
    }
}
