//! The first binding catches up before publishing and resumes an interrupted batch without duplicate operations.

#![cfg(test)]

mod common;

use common::ops::count_rows;
use common::*;
use kinige_crypto::secret::DekKey;
use kinige_crypto::{AccountId, Dek, open_operation};
use kinige_domain::groups::INBOX_ID;
use kinige_store::{BindingStage, PullPage, PulledEnvelope, Store};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const ACCOUNT: &str = "b8228341-585a-4cc5-b933-5f8338e2c971";
const GENERATION: u64 = 17;
const NOW: i64 = T0 + MINUTE;

fn dek() -> Dek {
    Dek::new(1, DekKey::from_bytes([0x17; 32])).unwrap()
}

fn start_binding(store: &Store) {
    let stored = store.install_sync_key(ACCOUNT, dek()).unwrap();
    assert_eq!(stored.generation, 0);
    assert_eq!(stored.binding, BindingStage::Pulling);
    store.start_binding_generation(GENERATION, 0).unwrap();
}

fn pull_page(after: i64, next: i64, head: i64, items: Vec<PulledEnvelope>) -> PullPage {
    PullPage {
        generation: GENERATION,
        after,
        next,
        head,
        epoch: 0,
        items,
    }
}

fn complete(store: &Store) {
    while store.queue_binding_batch(200, &moscow(NOW)).unwrap() != BindingStage::Complete {}
}

#[test]
fn confirmed_remote_deletion_keeps_local_entries_and_disables_the_old_outbox_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    store
        .bind_sync_for_test(ACCOUNT, dek(), GENERATION)
        .unwrap();
    store
        .send_message(
            INBOX_ID,
            "Synthetic note before remote deletion",
            &moscow(T0),
        )
        .unwrap();
    assert_eq!(count_rows(dir.path(), "change_outbox"), 1);
    assert!(store.retire_deleted_sync("unrelated account").is_err());
    store.retire_deleted_sync(ACCOUNT).unwrap();
    drop(store);

    let store = open_without_mirror(dir.path());
    assert!(store.sync_position().unwrap().is_none());
    assert!(store.install_sync_key(ACCOUNT, dek()).is_err());
    store.retire_deleted_sync(ACCOUNT).unwrap();
    store
        .send_message(INBOX_ID, "Synthetic note after deletion", &moscow(NOW))
        .unwrap();
    assert_eq!(count_rows(dir.path(), "message"), 2);
    assert_eq!(count_rows(dir.path(), "change_outbox"), 1);
}

#[test]
fn first_pull_preserves_both_journals_and_delays_publication_until_head() {
    let peer_dir = tempfile::tempdir().unwrap();
    let peer = open_without_mirror(peer_dir.path());
    peer.bind_sync_for_test(ACCOUNT, dek(), GENERATION).unwrap();
    let remote_note = peer
        .send_message(INBOX_ID, "Remote synthetic note", &moscow(T0))
        .unwrap();
    let remote_entry = peer.sync_outbox(4).unwrap().pop().unwrap();
    let remote = open_operation(
        &remote_entry.envelope,
        &AccountId::parse(ACCOUNT).unwrap(),
        &dek(),
    )
    .unwrap();
    let item = PulledEnvelope {
        seq: 1,
        entity: remote.header.entity,
        id: remote.header.id,
        op: remote.header.op,
        envelope: remote_entry.envelope,
    };

    let local_dir = tempfile::tempdir().unwrap();
    let local = open_without_mirror(local_dir.path());
    let old = local
        .send_message(
            INBOX_ID,
            "An old note that never left the journal",
            &moscow(T0 - 500 * 24 * 60 * MINUTE),
        )
        .unwrap();
    start_binding(&local);
    local
        .apply_sync_page(pull_page(0, 1, 3, vec![item]), &moscow(NOW))
        .unwrap();
    let during_pull = local
        .send_message(INBOX_ID, "Written between pull pages", &moscow(NOW))
        .unwrap();
    assert_eq!(
        local.queue_binding_batch(10, &moscow(NOW)).unwrap(),
        BindingStage::Pulling
    );
    assert_eq!(count_rows(local_dir.path(), "change_outbox"), 0);
    drop(local);

    let local = open_without_mirror(local_dir.path());
    let resumed = local.install_sync_key(ACCOUNT, dek()).unwrap();
    assert_eq!(resumed.cursor, 1);
    assert_eq!(resumed.binding, BindingStage::Pulling);
    local
        .apply_sync_page(pull_page(1, 3, 3, vec![]), &moscow(NOW))
        .unwrap();
    let during_queue = local
        .send_message(INBOX_ID, "Written while forming the backlog", &moscow(NOW))
        .unwrap();
    assert!(local.sync_outbox(10).unwrap().is_empty());
    complete(&local);
    assert_eq!(
        local.sync_position().unwrap().unwrap().binding,
        BindingStage::Complete
    );
    assert_eq!(count_rows(local_dir.path(), "message"), 4);
    let sent: Vec<String> = raw(local_dir.path())
        .prepare("SELECT entity_id FROM change_outbox WHERE entity = 'message' ORDER BY entity_id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut expected = [old.id, during_pull.id, during_queue.id];
    expected.sort();
    assert_eq!(sent, expected);
    assert!(!sent.contains(&remote_note.id));
    assert_eq!(count_rows(local_dir.path(), "sync_remote_seen"), 0);
}

const CHILD_DIR: &str = "KINIGE_BINDING_CRASH_DIR";
const CRASH_TEST: &str = "binding_100k_records_survives_a_kill_and_concurrent_entries";

#[test]
fn binding_100k_records_survives_a_kill_and_concurrent_entries() {
    if let Some(dir) = std::env::var_os(CHILD_DIR) {
        crash_child(&PathBuf::from(dir));
    }
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    let seed = store
        .send_message(INBOX_ID, "Synthetic pre-binding note", &moscow(T0))
        .unwrap();
    raw(dir.path()).execute(
        "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 99999) \
         INSERT INTO message (id, chat_id, body_md, journal_date, created_at, created_tz, hlc_json, schema_version, groups_raw) \
         SELECT printf('%08x-1111-4444-8888-777777777777', i), chat_id, body_md, journal_date, created_at, created_tz, \
                 hlc_json, schema_version, groups_raw FROM message, n WHERE id = ?1",
        [&seed.id],
    ).unwrap();
    assert_eq!(count_rows(dir.path(), "message"), 100_000);
    start_binding(&store);
    store
        .apply_sync_page(pull_page(0, 0, 0, vec![]), &moscow(NOW))
        .unwrap();
    for _ in 0..51 {
        assert_eq!(
            store.queue_binding_batch(200, &moscow(NOW)).unwrap(),
            BindingStage::Queueing
        );
    }
    assert_eq!(count_rows(dir.path(), "change_outbox"), 10_001);
    drop(store);

    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([CRASH_TEST, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_DIR, dir.path())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let ready = loop {
        if dir.path().join("binding-kill-ready").exists() {
            break true;
        }
        if child.try_wait().unwrap().is_some() || Instant::now() >= deadline {
            break false;
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let _ = child.kill();
    let status = child.wait().unwrap();
    assert!(
        ready,
        "child reached first insert of the next batch: {status}"
    );
    assert!(!status.success());
    assert_eq!(count_rows(dir.path(), "change_outbox"), 10_001);

    let store = open_without_mirror(dir.path());
    assert_eq!(
        store.install_sync_key(ACCOUNT, dek()).unwrap().binding,
        BindingStage::Queueing
    );
    std::thread::scope(|threads| {
        let concurrent = threads.spawn(|| {
            for i in 0..10 {
                store
                    .send_message(INBOX_ID, &format!("During binding {i}"), &moscow(NOW))
                    .unwrap();
            }
        });
        complete(&store);
        concurrent.join().unwrap();
    });
    let stats: (i64, i64) = raw(dir.path()).query_row(
        "SELECT COUNT(*), COUNT(DISTINCT entity_id) FROM change_outbox WHERE entity = 'message'", [], |r| Ok((r.get(0)?, r.get(1)?)),
    ).unwrap();
    assert_eq!(count_rows(dir.path(), "message"), 100_010);
    assert_eq!(stats, (100_010, 100_010));
    assert_eq!(store.sync_outbox(10).unwrap().len(), 10);
}

fn crash_child(dir: &Path) -> ! {
    let store = open_without_mirror(dir);
    store.install_sync_key(ACCOUNT, dek()).unwrap();
    let marker = dir.join("binding-kill-ready");
    store
        .set_after_enqueue_hook_for_test(move || {
            std::fs::write(&marker, b"ready").unwrap();
            loop {
                std::thread::park();
            }
        })
        .unwrap();
    store.queue_binding_batch(200, &moscow(NOW)).unwrap();
    panic!("binding batch bypassed the crash point")
}
