//! SQLite connection setup and panic-safe read execution (WAL, FULL synchronous, fullfsync).

use crate::StoreError;
use crate::error::{read_err, write_err};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

/// Runs `job` on the connection behind `reader`.
pub(crate) fn read_on<T>(
    reader: &Mutex<Connection>,
    job: impl FnOnce(&Connection) -> Result<T, StoreError>,
) -> Result<T, StoreError> {
    // A panic inside a read (the release profile now unwinds the stack) must not break all following reads: it is caught
    // here, the call gets `Internal`, and the lock, if it was poisoned anyway, is taken as is -- the read connection
    // (`query_only`; the query itself opens and closes a read transaction if needed) is consistent after unwinding.
    let conn = reader
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&conn))).unwrap_or_else(|_| {
        log::error!("panic in a read, the call is cancelled");
        Err(StoreError::Internal("panic during a read".into()))
    })
}

/// A connection with the shared settings. For reading it is `query_only`.
pub(crate) fn open_connection(path: &Path, read_only: bool) -> Result<Connection, StoreError> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags).map_err(write_err)?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(write_err)?;
    if read_only {
        conn.pragma_update(None, "query_only", true)
            .map_err(read_err)?;
    } else {
        // WAL: readers do not block the writer. FULL: a write is committed to disk before the reply (survives both a
        // process kill and a power loss, PRD §12.3).
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(write_err)?;
        conn.pragma_update(None, "synchronous", "FULL")
            .map_err(write_err)?;
        // macOS: a plain fsync does not flush the drive cache, F_FULLFSYNC does (otherwise a power loss can take away an
        // already confirmed write). On other OSes the pragma changes nothing.
        conn.pragma_update(None, "fullfsync", true)
            .map_err(write_err)?;
    }
    Ok(conn)
}
