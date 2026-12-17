CREATE TABLE element_locks (
                               document_id   TEXT        NOT NULL,
                               element_id    TEXT        NOT NULL,
                               locked_by     TEXT        NOT NULL,
                               lock_expires_at TIMESTAMPTZ NOT NULL,
                               PRIMARY KEY (document_id, element_id)
);

CREATE INDEX idx_element_locks_document ON element_locks (document_id);