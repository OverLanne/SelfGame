ALTER TABLE drafts ADD COLUMN summary TEXT;
CREATE INDEX drafts_updated_at ON drafts (updated_at);
CREATE INDEX draft_receipts_revision ON draft_receipts (draft_id, applied_revision);
INSERT INTO schema_migrations VALUES (4);
