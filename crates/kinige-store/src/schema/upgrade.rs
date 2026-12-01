use super::LATEST_VERSION;
use crate::error::read_err;
use crate::{Now, StoreError, backup, open_connection, time};
use std::path::Path;

/// Before migrating an existing database, check integrity and finish a backup (PRD §10.4).
pub(crate) fn prepare_migration(
    db_path: &Path,
    now: &Now,
    require_confirmation: bool,
) -> Result<(), StoreError> {
    if !std::fs::metadata(db_path).is_ok_and(|m| m.len() > 0) {
        return Ok(());
    }
    let conn = open_connection(db_path, true)?;
    let current: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(read_err)?;
    if current == 0 || current >= LATEST_VERSION {
        return Ok(());
    }
    if require_confirmation {
        return Err(StoreError::UpgradeRequired);
    }
    match backup::check_integrity(&conn) {
        // The index is derived and can be rebuilt on open.
        backup::Integrity::Ok | backup::Integrity::SearchIndex => {}
        backup::Integrity::Corrupt => {
            return Err(StoreError::Corrupt(
                "integrity check before the migration".into(),
            ));
        }
        backup::Integrity::Unknown => {
            return Err(StoreError::Read(
                "could not check integrity before the migration".into(),
            ));
        }
    }
    backup::before_migration(&conn, db_path, current, &time::utc_stamp(now.ms))
        .map_err(|_| StoreError::MigrationBackupFailed)
}
