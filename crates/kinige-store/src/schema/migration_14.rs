//! Migration 14 (slice 11, ADR-0001 §6.2). The first pull saves the server's groups independently of local merges.
//! The planner uses them to decide what must be published and discards them at the end of the binding.

pub(crate) const MIGRATION_14: &str = "
CREATE TABLE sync_remote_seen (
  entity TEXT NOT NULL,
  entity_id TEXT NOT NULL,
  groups_raw TEXT NOT NULL,
  hlc_json TEXT NOT NULL,
  PRIMARY KEY (entity, entity_id)
) WITHOUT ROWID;
";
