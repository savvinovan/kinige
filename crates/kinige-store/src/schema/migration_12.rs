//! Migration 12 (slice 11, ADR-0001 §6.1). The outbox stores sealed operations. Existing rows, stamps and tombstones
//! are unchanged. The first binding creates envelopes after pulling from the server.

pub(crate) const MIGRATION_12: &str = "
CREATE TABLE change_outbox (
  op_id TEXT PRIMARY KEY NOT NULL,
  entity TEXT NOT NULL,
  entity_id TEXT NOT NULL,
  envelope BLOB NOT NULL,
  created_at INTEGER NOT NULL,
  acked_seq INTEGER CHECK (acked_seq > 0)
);
CREATE INDEX change_outbox_entity ON change_outbox(entity, entity_id);
CREATE INDEX change_outbox_acked ON change_outbox(acked_seq) WHERE acked_seq IS NOT NULL;
";
