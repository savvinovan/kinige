//! Keep the lineage of confirmed cascades for a restore (ADR-0001 §6.3). `cascade_of` still clears on confirmation.

pub(crate) const MIGRATION_16: &str = "
ALTER TABLE tombstone ADD COLUMN known_parent TEXT;
UPDATE tombstone SET known_parent = cascade_of WHERE cascade_of IS NOT NULL;
";
