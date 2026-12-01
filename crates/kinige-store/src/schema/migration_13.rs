//! Migration 13 (slice 11, ADR-0001 §5.4 and appendix §C). Deferred envelopes and quarantined records are local.
//! An oversized revision stays readable on the originating device and is not retried on every sync.

pub(crate) const MIGRATION_13: &str = "
CREATE TABLE pending_unknown (
  generation TEXT NOT NULL,
  seq INTEGER NOT NULL CHECK (seq > 0),
  entity TEXT NOT NULL,
  entity_id TEXT NOT NULL,
  op_id TEXT NOT NULL,
  envelope BLOB NOT NULL,
  PRIMARY KEY (generation, seq)
);
CREATE INDEX pending_unknown_entity ON pending_unknown(entity, entity_id);

CREATE TABLE quarantine (
  id TEXT PRIMARY KEY NOT NULL,
  entity TEXT NOT NULL,
  entity_id TEXT NOT NULL,
  payload BLOB NOT NULL,
  reason TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX quarantine_entity ON quarantine(entity, entity_id);

CREATE TABLE sync_local_revision (
  revision_id TEXT PRIMARY KEY NOT NULL
);
";
