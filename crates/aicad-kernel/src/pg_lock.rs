use crate::lock::{LockError, LockManager, LockOwner};
use async_trait::async_trait;
use sqlx::PgPool;
use std::time::Duration;

pub struct PgLockManager {
    pool: PgPool,
}

impl PgLockManager {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl LockManager for PgLockManager {
    async fn acquire(
        &self,
        document_id: &str,
        owner: LockOwner,
        ttl: Duration,
    ) -> Result<(), LockError> {
        // Атомарно: UPDATE только если (нет блокировки) или (истекла) или (наш же owner).
        let affected = sqlx::query(
            r#"
            UPDATE document_revisions
            SET locked_by = $2,
                lock_expires_at = NOW() + ($3 || ' milliseconds')::interval
            WHERE document_id = $1
              AND revision = (
                  SELECT MAX(revision) FROM document_revisions WHERE document_id = $1
              )
              AND (
                  locked_by IS NULL
                  OR locked_by = $2
                  OR lock_expires_at < NOW()
              )
            "#,
        )
            .bind(document_id)
            .bind(&owner.0)
            .bind(ttl.as_millis() as i64)
            .execute(&self.pool)
            .await
            .map_err(|e| LockError::Backend(e.to_string()))?
            .rows_affected();

        if affected > 0 {
            return Ok(());
        }

        let current: Option<(String, Option<chrono::DateTime<chrono::Utc>>)> = sqlx::query_as(
            r#"
            SELECT locked_by, lock_expires_at
            FROM document_revisions
            WHERE document_id = $1 AND locked_by IS NOT NULL
            ORDER BY revision DESC
            LIMIT 1
            "#,
        )
            .bind(document_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| LockError::Backend(e.to_string()))?;

        match current {
            Some((who, expires)) => Err(LockError::AlreadyLocked {
                owner: LockOwner(who),
                expires_in: expires
                    .map(|e| (e - chrono::Utc::now()).to_std().unwrap_or_default())
                    .unwrap_or_default(),
            }),
            None => Err(LockError::Backend("lock update failed".into())),
        }
    }

    async fn renew(
        &self,
        document_id: &str,
        owner: LockOwner,
        ttl: Duration,
    ) -> Result<(), LockError> {
        let affected = sqlx::query(
            r#"
            UPDATE document_revisions
            SET lock_expires_at = NOW() + ($3 || ' milliseconds')::interval
            WHERE document_id = $1
              AND revision = (
                  SELECT MAX(revision) FROM document_revisions WHERE document_id = $1
              )
              AND locked_by = $2
              AND lock_expires_at > NOW()
            "#,
        )
            .bind(document_id)
            .bind(&owner.0)
            .bind(ttl.as_millis() as i64)
            .execute(&self.pool)
            .await
            .map_err(|e| LockError::Backend(e.to_string()))?
            .rows_affected();

        if affected > 0 {
            Ok(())
        } else {
            Err(LockError::NotOwner { current: owner })
        }
    }

    async fn release(&self, document_id: &str, owner: LockOwner) -> Result<(), LockError> {
        let affected = sqlx::query(
            r#"
            UPDATE document_revisions
            SET locked_by = NULL, lock_expires_at = NULL
            WHERE document_id = $1
              AND revision = (
                  SELECT MAX(revision) FROM document_revisions WHERE document_id = $1
              )
              AND locked_by = $2
            "#,
        )
            .bind(document_id)
            .bind(&owner.0)
            .execute(&self.pool)
            .await
            .map_err(|e| LockError::Backend(e.to_string()))?
            .rows_affected();

        if affected > 0 {
            Ok(())
        } else {
            Err(LockError::NotOwner { current: owner })
        }
    }

    async fn owner(&self, document_id: &str) -> Result<Option<LockOwner>, LockError> {
        let row: Option<(String, Option<chrono::DateTime<chrono::Utc>>)> = sqlx::query_as(
            r#"
            SELECT locked_by, lock_expires_at
            FROM document_revisions
            WHERE document_id = $1 AND locked_by IS NOT NULL
            ORDER BY revision DESC
            LIMIT 1
            "#,
        )
            .bind(document_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| LockError::Backend(e.to_string()))?;

        Ok(match row {
            Some((who, Some(expires))) if expires > chrono::Utc::now() => {
                Some(LockOwner(who))
            }
            _ => None,
        })
    }
}