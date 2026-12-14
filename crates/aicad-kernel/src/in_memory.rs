use crate::{DocumentStore, StoreError};
use aicad_protocol::Document;
use async_trait::async_trait;
use std::collections::HashMap;
use tokio::sync::Mutex;

#[derive(Default)]
pub struct InMemoryStore {
    inner: Mutex<HashMap<String, Vec<Document>>>,
}

#[async_trait]
impl DocumentStore for InMemoryStore {
    async fn store(&self, doc: &Document) -> Result<i64, StoreError> {
        let mut map = self.inner.lock().await;
        let versions = map.entry(doc.document_id.clone()).or_default();
        versions.push(doc.clone());
        Ok(versions.len() as i64)
    }

    async fn load(&self, id: &str) -> Result<Option<(i64, Document)>, StoreError> {
        let map = self.inner.lock().await;
        Ok(map
            .get(id)
            .and_then(|v| v.last().cloned().map(|d| (v.len() as i64, d))))
    }
}
