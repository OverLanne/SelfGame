CREATE TABLE IF NOT EXISTS drafts (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL,
    updated_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE IF NOT EXISTS draft_operations (
    draft_id TEXT NOT NULL REFERENCES drafts(id) ON DELETE CASCADE,
    operation_id TEXT NOT NULL,
    response TEXT NOT NULL,
    PRIMARY KEY (draft_id, operation_id)
);
INSERT OR IGNORE INTO schema_migrations VALUES (2);
