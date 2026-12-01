//! Import and failures (slice 4, task 4.8): a stop between batches, a batch write failure, a copy failure, `abort` between batches and
//! in the middle of a batch. There are no half batches, a repeated import delivers the rest without duplicates.

// The root of the integration tests is entirely test code: `cfg(test)` gives helpers outside #[test] the same
// clippy.toml relaxations (unwrap/expect/panic/indexing) as the tests in src/.
#![cfg(test)]
#![allow(clippy::disallowed_methods)] // `thread::spawn` is forbidden in app code (clippy.toml), the test needs a thread without handling a spawn failure

mod common;

use common::import::*;
use common::*;
use kinige_domain::ErrorCode;
use kinige_domain::Language;
use kinige_domain::groups::INBOX_ID;
use kinige_domain::import::ImportProgress;
use kinige_store::{StoreError, backups_dir};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Entries, `message_ext` rows and search index rows.
fn counts(dir: &std::path::Path) -> (i64, i64, i64) {
    let conn = raw(dir);
    let n = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    (
        n("SELECT COUNT(*) FROM message"),
        n("SELECT COUNT(*) FROM message_ext"),
        n("SELECT COUNT(*) FROM search_map"),
    )
}

fn assert_consistent(dir: &std::path::Path, expected: i64) {
    let (messages, ext, indexed) = counts(dir);
    assert_eq!((messages, ext, indexed), (expected, expected, expected));
    let integrity: String = raw(dir)
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    let duplicates: i64 = raw(dir)
        .query_row(
            "SELECT COUNT(*) FROM (SELECT ext_json FROM message GROUP BY ext_json HAVING COUNT(*) > 1)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(duplicates, 0, "no duplicates");
}

#[test]
fn stop_after_the_first_batch_then_the_rest_without_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    let export = parse(&saved_n(1_200));
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let report = store
        .import_telegram(
            export.clone(),
            all_chats(&export),
            Language::Ru,
            &now(),
            move |p: ImportProgress| {
                if p.done >= 500 {
                    flag.store(true, Ordering::SeqCst);
                }
            },
            stop,
        )
        .unwrap();
    assert!(report.stopped);
    assert_eq!(report.imported, 500);
    assert_consistent(dir.path(), 500);
    let rest = run(&store, &export, &[]).unwrap();
    assert!(!rest.stopped);
    assert_eq!((rest.imported, rest.skipped_existing), (700, 500));
    assert_consistent(dir.path(), 1_200);
}

#[test]
fn stop_before_anything_writes_nothing_and_takes_no_copy() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    let export = parse(&saved_n(10));
    let report = store
        .import_telegram(
            export.clone(),
            all_chats(&export),
            Language::Ru,
            &now(),
            |_| {},
            Arc::new(AtomicBool::new(true)),
        )
        .unwrap();
    assert!(report.stopped);
    assert_eq!(report.imported, 0);
    assert_eq!(report.backup_name, None);
    assert_eq!(counts(dir.path()).0, 0);
}

#[test]
fn a_failing_batch_is_not_written_at_all_and_the_next_run_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    let export = parse(&saved_n(1_200));
    // A failure in the middle of the second batch (message 700): the batch rolls back entirely, with the index, tags and `message_ext`.
    raw(dir.path())
        .execute_batch(
            "CREATE TRIGGER fail_batch BEFORE INSERT ON message_ext WHEN NEW.ext_msg = '700' \
             BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
        )
        .unwrap();
    let error = run(&store, &export, &[]).unwrap_err();
    assert_eq!(error.code(), ErrorCode::StoreWriteFailed);
    assert_consistent(dir.path(), 500);
    raw(dir.path())
        .execute_batch("DROP TRIGGER fail_batch;")
        .unwrap();
    let rest = run(&store, &export, &[]).unwrap();
    assert_eq!((rest.imported, rest.skipped_existing), (700, 500));
    assert_consistent(dir.path(), 1_200);
}

#[test]
fn a_failed_copy_cancels_the_import_before_any_write() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    store.send_message(INBOX_ID, "своя", &moscow(T0)).unwrap();
    // A file lies where the copies folder should be: a copy cannot be taken.
    std::fs::write(backups_dir(&db_path(dir.path())), b"not a folder").unwrap();
    let error = run(&store, &parse(&saved_n(20)), &[]).unwrap_err();
    assert!(matches!(error, StoreError::ImportBackupFailed));
    assert_eq!(error.code(), ErrorCode::ImportBackupFailed);
    assert_eq!(counts(dir.path()).0, 1, "not a single imported entry");
    assert_eq!(counts(dir.path()).1, 0);
}

const CHILD_ENV: &str = "KINIGE_IMPORT_ABORT_DIR";
const MODE_ENV: &str = "KINIGE_IMPORT_ABORT_MODE";

/// Child process: imports 1200 messages; `between` is `abort` right after the first batch is committed, `inside` is `abort`
/// in the middle of the second (its write gets stuck in a trigger).
fn child(dir: &std::path::Path, mode: &str) -> ! {
    let store = open_without_mirror(dir);
    let export = parse(&saved_n(1_200));
    if mode == "inside" {
        raw(dir)
            .execute_batch(
                "CREATE TRIGGER stall_batch BEFORE INSERT ON message_ext WHEN NEW.ext_msg = '700' BEGIN \
                 SELECT count(*) FROM (WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 4000000000) \
                 SELECT x FROM c); END;",
            )
            .unwrap();
    }
    let abort_after_first = mode == "between";
    let abort_inside_second = mode == "inside";
    let timer_started = Arc::new(AtomicBool::new(false));
    let _ = store.import_telegram(
        export.clone(),
        all_chats(&export),
        Language::Ru,
        &now(),
        move |p| {
            if p.done < 500 {
                return;
            }
            if abort_after_first {
                std::process::abort();
            }
            // Start the abort timer only once the first 500-message batch has committed (KINIG-167): on a slow runner a
            // fixed sleep started before the import could fire before the first batch committed.
            if abort_inside_second && !timer_started.swap(true, Ordering::SeqCst) {
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    std::process::abort();
                });
            }
        },
        Arc::new(AtomicBool::new(false)),
    );
    std::process::exit(0);
}

fn killed_import(mode: &str, test: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, dir.path())
        .env(MODE_ENV, mode)
        .status()
        .unwrap();
    assert!(!status.success(), "the child process should have died");
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(status.signal(), Some(6), "SIGABRT");
    }
    dir
}

fn finish_after_kill(dir: &std::path::Path) {
    // Next launch: the database is intact, a batch is either entirely there or not there at all.
    assert_consistent(dir, 500);
    let store = open_without_mirror(dir);
    let export = parse(&saved_n(1_200));
    let rest = run(&store, &export, &[]).unwrap();
    assert_eq!((rest.imported, rest.skipped_existing), (700, 500));
    assert_consistent(dir, 1_200);
    // The Markdown copy marks survived: every imported day is marked or already written.
    let days: i64 = raw(dir)
        .query_row(
            "SELECT COUNT(DISTINCT journal_date) FROM message",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let marked: i64 = raw(dir)
        .query_row("SELECT COUNT(*) FROM mirror_dirty", [], |r| r.get(0))
        .unwrap();
    assert_eq!(marked, days);
}

#[test]
fn abort_between_batches_leaves_whole_batches_and_the_next_run_finishes() {
    let name = "abort_between_batches_leaves_whole_batches_and_the_next_run_finishes";
    if let Ok(dir) = std::env::var(CHILD_ENV) {
        child(dir.as_ref(), &std::env::var(MODE_ENV).unwrap());
    }
    let dir = killed_import("between", name);
    finish_after_kill(dir.path());
}

#[test]
fn abort_in_the_middle_of_a_batch_leaves_no_half_batch() {
    let name = "abort_in_the_middle_of_a_batch_leaves_no_half_batch";
    if let Ok(dir) = std::env::var(CHILD_ENV) {
        child(dir.as_ref(), &std::env::var(MODE_ENV).unwrap());
    }
    let dir = killed_import("inside", name);
    // The delay trigger stayed in the child process database: it is removed before the repeated import.
    raw(dir.path())
        .execute_batch("DROP TRIGGER IF EXISTS stall_batch;")
        .unwrap();
    finish_after_kill(dir.path());
}
