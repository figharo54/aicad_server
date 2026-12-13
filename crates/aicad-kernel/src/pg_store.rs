use crate::{DocumentStore, StoreError};
use aicad_protocol::Document;
use async_trait::async_trait;
use sqlx::PgPool;

pub struct PgDocumentStore {
    pool: PgPool,
}

impl PgDocumentStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl DocumentStore for PgDocumentStore {
    async fn store(&self, doc: &Document) -> Result<i64, StoreError> {
        let body = serde_json::to_value(doc)
            .map_err(|e| StoreError::Backend(format!("serialize: {e}")))?;

        // Транзакция: вычисляем следующую ревизию и вставляем — атомарно.
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| StoreError::Backend(format!("begin: {e}")))?;

        // Блокируем строки документа, чтобы два клиента не получили одну ревизию.
        // FOR UPDATE блокирует только существующие строки; для нового документа
        // используем advisory lock по хешу document_id.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
            .bind(&doc.document_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| StoreError::Backend(format!("advisory lock: {e}")))?;

        let next_rev: i64 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(revision), 0) + 1
             FROM document_revisions
             WHERE document_id = $1",
        )
            .bind(&doc.document_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| StoreError::Backend(format!("next revision: {e}")))?;

        sqlx::query(
            "INSERT INTO document_revisions (document_id, revision, body)
             VALUES ($1, $2, $3)",
        )
            .bind(&doc.document_id)
            .bind(next_rev)
            .bind(&body)
            .execute(&mut *tx)
            .await
            .map_err(|e| StoreError::Backend(format!("insert: {e}")))?;

        tx.commit()
            .await
            .map_err(|e| StoreError::Backend(format!("commit: {e}")))?;

        Ok(next_rev)
    }

    async fn load(&self, document_id: &str) -> Result<Option<(i64, Document)>, StoreError> {
        let row: Option<(i64, serde_json::Value)> = sqlx::query_as(
            "SELECT revision, body
             FROM document_revisions
             WHERE document_id = $1
             ORDER BY revision DESC
             LIMIT 1",
        )
            .bind(document_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| StoreError::Backend(format!("load: {e}")))?;

        match row {
            Some((rev, body)) => {
                let doc: Document = serde_json::from_value(body)
                    .map_err(|e| StoreError::Backend(format!("deserialize: {e}")))?;
                Ok(Some((rev, doc)))
            }
            None => Ok(None),
        }
    }
}