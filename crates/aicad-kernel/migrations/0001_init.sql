CREATE TABLE document_revisions (
                                    document_id   TEXT        NOT NULL,
                                    revision      BIGINT      NOT NULL,
                                    body          JSONB       NOT NULL,
                                    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                                    owner_id      TEXT,                      -- задел под многопользовательскую работу
                                    locked_by     TEXT,                      -- кто редактирует (задел)
                                    lock_expires_at TIMESTAMPTZ,             -- когда блокировка истекает (задел)
                                    PRIMARY KEY (document_id, revision)
);

-- Индекс для быстрого получения последней ревизии по document_id
CREATE INDEX idx_document_revisions_latest
    ON document_revisions (document_id, revision DESC);