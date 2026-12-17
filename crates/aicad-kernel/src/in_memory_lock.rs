use crate::lock::{LockError, LockManager, LockOwner};
use async_trait::async_trait;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// Ключ блокировки: документ + опциональный элемент.
/// `element_id = None` — блокировка документа целиком.
/// `element_id = Some(id)` — блокировка конкретного элемента.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct LockKey {
    document_id: String,
    element_id: Option<String>,
}

impl LockKey {
    fn doc(document_id: &str) -> Self {
        Self {
            document_id: document_id.to_string(),
            element_id: None,
        }
    }

    fn element(document_id: &str, element_id: &str) -> Self {
        Self {
            document_id: document_id.to_string(),
            element_id: Some(element_id.to_string()),
        }
    }
}

#[derive(Debug, Clone)]
struct LockEntry {
    owner: LockOwner,
    expires_at: Instant,
}

#[derive(Default)]
pub struct InMemoryLockManager {
    inner: Mutex<HashMap<LockKey, LockEntry>>,
}

impl InMemoryLockManager {
    pub fn new() -> Self {
        Self::default()
    }

    fn purge_expired(map: &mut HashMap<LockKey, LockEntry>, now: Instant) {
        map.retain(|_, entry| entry.expires_at > now);
    }

    fn is_document_locked_by_other(
        map: &HashMap<LockKey, LockEntry>,
        document_id: &str,
        owner: &LockOwner,
    ) -> Option<LockOwner> {
        map.get(&LockKey::doc(document_id))
            .filter(|entry| &entry.owner != owner)
            .map(|entry| entry.owner.clone())
    }
}

#[async_trait]
impl LockManager for InMemoryLockManager {
    async fn acquire(
        &self,
        document_id: &str,
        owner: LockOwner,
        ttl: Duration,
    ) -> Result<(), LockError> {
        let mut map = self.inner.lock().await;
        let now = Instant::now();
        Self::purge_expired(&mut map, now);

        let key = LockKey::doc(document_id);
        if let Some(existing) = map.get(&key) {
            if existing.owner == owner {
                let entry = map.get_mut(&key).unwrap();
                entry.expires_at = now + ttl;
                return Ok(());
            }
            return Err(LockError::AlreadyLocked {
                owner: existing.owner.clone(),
                expires_in: existing.expires_at.saturating_duration_since(now),
            });
        }

        map.insert(
            key,
            LockEntry {
                owner,
                expires_at: now + ttl,
            },
        );
        Ok(())
    }

    async fn renew(
        &self,
        document_id: &str,
        owner: LockOwner,
        ttl: Duration,
    ) -> Result<(), LockError> {
        let mut map = self.inner.lock().await;
        let now = Instant::now();
        Self::purge_expired(&mut map, now);

        let key = LockKey::doc(document_id);
        match map.get_mut(&key) {
            Some(entry) if entry.owner == owner => {
                entry.expires_at = now + ttl;
                Ok(())
            }
            Some(entry) => Err(LockError::NotOwner {
                current: entry.owner.clone(),
            }),
            None => Err(LockError::Expired),
        }
    }

    async fn release(&self, document_id: &str, owner: LockOwner) -> Result<(), LockError> {
        let mut map = self.inner.lock().await;
        let now = Instant::now();
        Self::purge_expired(&mut map, now);

        let key = LockKey::doc(document_id);
        match map.get(&key) {
            Some(entry) if entry.owner == owner => {
                map.remove(&key);
                Ok(())
            }
            Some(entry) => Err(LockError::NotOwner {
                current: entry.owner.clone(),
            }),
            None => Err(LockError::Expired),
        }
    }

    async fn owner(&self, document_id: &str) -> Result<Option<LockOwner>, LockError> {
        let mut map = self.inner.lock().await;
        Self::purge_expired(&mut map, Instant::now());
        let key = LockKey::doc(document_id);
        Ok(map.get(&key).map(|e| e.owner.clone()))
    }

    async fn acquire_element(
        &self,
        document_id: &str,
        element_id: &str,
        owner: LockOwner,
        ttl: Duration,
    ) -> Result<(), LockError> {
        let mut map = self.inner.lock().await;
        let now = Instant::now();
        Self::purge_expired(&mut map, now);

        // Если документ заблокирован целиком другим владельцем — нельзя взять элемент.
        if let Some(owner_doc) = Self::is_document_locked_by_other(&map, document_id, &owner) {
            return Err(LockError::AlreadyLocked {
                owner: owner_doc,
                expires_in: Duration::ZERO,
            });
        }

        let key = LockKey::element(document_id, element_id);
        if let Some(existing) = map.get(&key) {
            if existing.owner == owner {
                let entry = map.get_mut(&key).unwrap();
                entry.expires_at = now + ttl;
                return Ok(());
            }
            return Err(LockError::AlreadyLocked {
                owner: existing.owner.clone(),
                expires_in: existing.expires_at.saturating_duration_since(now),
            });
        }

        map.insert(
            key,
            LockEntry {
                owner,
                expires_at: now + ttl,
            },
        );
        Ok(())
    }

    async fn release_element(
        &self,
        document_id: &str,
        element_id: &str,
        owner: LockOwner,
    ) -> Result<(), LockError> {
        let mut map = self.inner.lock().await;
        let now = Instant::now();
        Self::purge_expired(&mut map, now);

        let key = LockKey::element(document_id, element_id);
        match map.get(&key) {
            Some(entry) if entry.owner == owner => {
                map.remove(&key);
                Ok(())
            }
            Some(entry) => Err(LockError::NotOwner {
                current: entry.owner.clone(),
            }),
            None => Err(LockError::Expired),
        }
    }

    async fn element_owner(
        &self,
        document_id: &str,
        element_id: &str,
    ) -> Result<Option<LockOwner>, LockError> {
        let mut map = self.inner.lock().await;
        Self::purge_expired(&mut map, Instant::now());
        let key = LockKey::element(document_id, element_id);
        Ok(map.get(&key).map(|e| e.owner.clone()))
    }
}
