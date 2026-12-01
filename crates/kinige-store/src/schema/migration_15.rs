//! Migration 15 (slice 11, ADR-0001 §3.5 and §3.6). Persist purge intent, the kind of pending operations and
//! confirmation of tombstones. A legacy tombstone has not yet been confirmed by the server.

pub(crate) const MIGRATION_15: &str = "
ALTER TABLE change_outbox ADD COLUMN kind TEXT NOT NULL DEFAULT 'upsert' CHECK (kind IN ('upsert', 'purged'));
CREATE UNIQUE INDEX change_outbox_pending_purge ON change_outbox(entity, entity_id)
WHERE kind = 'purged' AND acked_seq IS NULL;

ALTER TABLE tombstone ADD COLUMN confirmed INTEGER NOT NULL DEFAULT 0 CHECK (confirmed IN (0, 1));
ALTER TABLE tombstone ADD COLUMN remote_blob_id TEXT;
CREATE INDEX tombstone_cascade ON tombstone(cascade_of) WHERE cascade_of IS NOT NULL;

CREATE TABLE sync_purge_request (
  entity TEXT NOT NULL,
  entity_id TEXT NOT NULL,
  PRIMARY KEY (entity, entity_id)
) WITHOUT ROWID;
";
