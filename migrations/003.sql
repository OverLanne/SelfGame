CREATE TABLE draft_receipts (
    draft_id TEXT NOT NULL REFERENCES drafts(id) ON DELETE CASCADE,
    operation_id TEXT NOT NULL,
    applied_revision INTEGER NOT NULL,
    PRIMARY KEY (draft_id, operation_id)
);
INSERT INTO draft_receipts
SELECT draft_id, operation_id, json_extract(response, '$.revision') FROM draft_operations;
DROP TABLE draft_operations;
INSERT INTO schema_migrations VALUES (3);
