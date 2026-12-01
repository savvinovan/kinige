//! A clock-skew reply applies to the exact rejected operation, not to all queued work.

pub(crate) const MIGRATION_17: &str = "
ALTER TABLE change_outbox ADD COLUMN skew_observed_at INTEGER;
";
