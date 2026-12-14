use crate::lock::{LockError, LockManager, LockOwner};
use async_trait::async_trait;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
struct LockEntry {
    owner: LockOwner,
    expires_at: Instant,
}

#[derive(Default)]
pub struct InMemoryLockManager {
    inner: Mutex<HashMap<String, LockEntry>>,
}

impl InMemoryLockManager {
    pub fn new() -> Self {
        Self::default()
    }

    fn purge_expired(map: &mut HashMap<String, LockEntry>, now: Instant) {
        map.retain(|_, entry| entry.expires_at > now);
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

        if let Some(existing) = map.get(document_id) {
            if existing.owner == owner {
                let entry = map.get_mut(document_id).unwrap();
                entry.expires_at = now + ttl;
                return Ok(());
            }
            return Err(LockError::AlreadyLocked {
                owner: existing.owner.clone(),
                expires_in: existing.expires_at.saturating_duration_since(now),
            });
        }

        map.insert(
            document_id.to_string(),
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

        match map.get_mut(document_id) {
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

        match map.get(document_id) {
            Some(entry) if entry.owner == owner => {
                map.remove(document_id);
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
        Ok(map.get(document_id).map(|e| e.owner.clone()))
    }
}
