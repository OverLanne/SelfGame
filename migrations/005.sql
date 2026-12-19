CREATE TABLE draft_import_receipts (
    operation_id TEXT PRIMARY KEY,
    draft_id TEXT NOT NULL REFERENCES drafts(id) ON DELETE CASCADE
);
INSERT INTO schema_migrations VALUES (5);
