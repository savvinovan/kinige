//! The regular writer saves a journal change and its authenticated envelope together (ADR-0001 §6.1).

#![cfg(test)]

mod common;

use common::old_db::downgrade_to;
use common::ops::count_rows;
use common::*;
use kinige_crypto::secret::DekKey;
use kinige_crypto::{AccountId, Dek, open_operation};
use kinige_domain::groups::INBOX_ID;
use kinige_domain::sync::Versioned;
use kinige_store::{LATEST_VERSION, Store};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const ACCOUNT: &str = "82888d59-ad20-475e-ae83-69e2ff5df0f8";
const GENERATION: u64 = 91;
const BODY: &str = "A synthetic journal entry with a #test tag";

fn key() -> Dek {
    Dek::new(1, DekKey::from_bytes([0x23; 32])).unwrap()
}

fn bind(store: &Store) {
    store
        .bind_sync_for_test(ACCOUNT, key(), GENERATION)
        .unwrap();
}

#[test]
fn retry_reuses_the_bytes_after_restart_and_the_cursor_removes_the_acked_row() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    store
        .send_message(INBOX_ID, "Before binding", &moscow(T0))
        .unwrap();
    assert_eq!(count_rows(dir.path(), "change_outbox"), 0);
    bind(&store);
    let entry = store
        .send_message(INBOX_ID, BODY, &moscow(T0 + MINUTE))
        .unwrap();
    let first = store.sync_outbox(10).unwrap().pop().unwrap();
    let op = open_operation(&first.envelope, &AccountId::parse(ACCOUNT).unwrap(), &key()).unwrap();
    assert_eq!(op.header.op, first.op_id);
    assert_eq!(op.header.entity, "message");
    assert_eq!(op.header.id, entry.id);
    assert!(
        !first
            .envelope
            .windows(BODY.len())
            .any(|slice| slice == BODY.as_bytes())
    );
    let conn = raw(dir.path());
    let (raw, stamps): (String, String) = conn
        .query_row(
            "SELECT groups_raw, hlc_json FROM message WHERE id = ?1",
            [&entry.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let record = Versioned::from_columns(&raw, &stamps).unwrap();
    for (name, group) in record.groups() {
        assert_eq!(op.groups[name], group.raw);
        assert_eq!(op.header.groups[name].h, group.hlc);
        assert_eq!(op.header.groups[name].sv, group.sv);
    }
    drop(store);

    let store = open_without_mirror(dir.path());
    let retry = store.sync_outbox(10).unwrap().pop().unwrap();
    assert_eq!(retry.op_id, first.op_id);
    assert_eq!(retry.envelope, first.envelope);
    store
        .record_sync_ack(GENERATION - 1, &retry.op_id, 12)
        .unwrap();
    assert_eq!(store.sync_outbox(10).unwrap().len(), 1);
    store.record_sync_ack(GENERATION, &retry.op_id, 12).unwrap();
    assert!(store.sync_outbox(10).unwrap().is_empty());
    let status: (i64, i64) = conn
        .query_row(
            "SELECT message.server_known, change_outbox.acked_seq FROM message JOIN change_outbox \
         ON entity_id = message.id WHERE op_id = ?1",
            [&retry.op_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(status, (1, 12));
    store.advance_sync_cursor_for_test(11).unwrap();
    assert_eq!(count_rows(dir.path(), "change_outbox"), 1);
    store.advance_sync_cursor_for_test(12).unwrap();
    assert_eq!(count_rows(dir.path(), "change_outbox"), 0);
    store.record_sync_ack(GENERATION, &retry.op_id, 12).unwrap();
}

#[test]
fn missing_key_or_failed_outbox_insert_rolls_back_the_entry() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    bind(&store);
    drop(store);
    let store = open_without_mirror(dir.path());
    assert!(store.send_message(INBOX_ID, BODY, &moscow(T0)).is_err());
    assert_eq!(count_rows(dir.path(), "message"), 0);
    assert_eq!(count_rows(dir.path(), "change_outbox"), 0);

    bind(&store);
    let conn = raw(dir.path());
    conn.execute_batch(
        "CREATE TRIGGER reject_envelope BEFORE INSERT ON change_outbox \
         BEGIN SELECT RAISE(ABORT, 'injected outbox error'); END;",
    )
    .unwrap();
    assert!(store.send_message(INBOX_ID, BODY, &moscow(T0)).is_err());
    assert_eq!(count_rows(dir.path(), "message"), 0);
    assert_eq!(count_rows(dir.path(), "change_outbox"), 0);
    conn.execute_batch("DROP TRIGGER reject_envelope").unwrap();
    store.send_message(INBOX_ID, BODY, &moscow(T0)).unwrap();
    assert_eq!(count_rows(dir.path(), "message"), 1);
    assert_eq!(count_rows(dir.path(), "change_outbox"), 1);
}

const CHILD_DIR: &str = "KINIGE_OUTBOX_CRASH_CHILD_DIR";
const CHILD_PHASE: &str = "KINIGE_OUTBOX_CRASH_CHILD_PHASE";
const CRASH_TEST: &str = "killing_the_writer_around_commit_never_splits_the_entry_and_envelope";

#[test]
fn killing_the_writer_around_commit_never_splits_the_entry_and_envelope() {
    if let Some(dir) = std::env::var_os(CHILD_DIR) {
        crash_child(&PathBuf::from(dir), &std::env::var(CHILD_PHASE).unwrap());
    }
    for (phase, committed) in [("before", false), ("after", true)] {
        let dir = tempfile::tempdir().unwrap();
        let store = open_without_mirror(dir.path());
        store
            .send_message(INBOX_ID, "A v11 note", &moscow(T0 - MINUTE))
            .unwrap();
        store
            .save_chat_draft(INBOX_ID, "Draft for the new entry", None, &moscow(T0))
            .unwrap();
        drop(store);
        downgrade_to(dir.path(), 11);

        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([CRASH_TEST, "--exact", "--nocapture", "--test-threads=1"])
            .env(CHILD_DIR, dir.path())
            .env(CHILD_PHASE, phase)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let reached = loop {
            if dir.path().join("outbox-kill-ready").exists() {
                break true;
            }
            if child.try_wait().unwrap().is_some() || Instant::now() >= deadline {
                break false;
            }
            std::thread::sleep(Duration::from_millis(15));
        };
        let _ = child.kill();
        let status = child.wait().unwrap();
        assert!(reached, "child must reach the {phase} checkpoint: {status}");
        assert!(!status.success());
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(status.signal(), Some(9));
        }

        let store = open_without_mirror(dir.path());
        let conn = raw(dir.path());
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, LATEST_VERSION);
        assert_eq!(count_rows(dir.path(), "message"), 1 + i64::from(committed));
        assert_eq!(count_rows(dir.path(), "draft"), i64::from(!committed));
        let envelopes = store.sync_outbox(10).unwrap();
        assert_eq!(envelopes.len(), usize::from(committed));
        if let Some(envelope) = envelopes.first() {
            let op = open_operation(
                &envelope.envelope,
                &AccountId::parse(ACCOUNT).unwrap(),
                &key(),
            )
            .unwrap();
            let body: String = conn
                .query_row(
                    "SELECT body_md FROM message WHERE id = ?1",
                    [&op.header.id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(body, BODY);
            assert!(op.groups["body"].contains(BODY));
        }
    }
}

fn crash_child(dir: &Path, phase: &str) -> ! {
    let store = open_without_mirror(dir);
    bind(&store);
    let marker = dir.join("outbox-kill-ready");
    if phase == "before" {
        let marker = marker.clone();
        store
            .set_after_enqueue_hook_for_test(move || wait_for_kill(&marker))
            .unwrap();
    }
    store.send_message(INBOX_ID, BODY, &moscow(T0)).unwrap();
    assert_eq!(phase, "after", "the before-commit hook was bypassed");
    wait_for_kill(&marker)
}

fn wait_for_kill(marker: &Path) -> ! {
    fs::write(marker, b"ready").unwrap();
    loop {
        std::thread::park();
    }
}
