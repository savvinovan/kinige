//! Replacing a blob requires a confirmed new reference before deleting the previous object.

pub(crate) const MIGRATION_18: &str = "
CREATE TABLE sync_blob_replacement (
  attachment_id TEXT NOT NULL,
  previous_id TEXT NOT NULL,
  candidate_id TEXT PRIMARY KEY,
  core_hlc TEXT NOT NULL
);
CREATE INDEX sync_blob_replacement_attachment ON sync_blob_replacement(attachment_id);
CREATE INDEX sync_attachment_blob ON attachment(remote_blob_id);

CREATE TABLE sync_blob_cleanup (
  blob_id TEXT PRIMARY KEY,
  generation TEXT NOT NULL
);
";
