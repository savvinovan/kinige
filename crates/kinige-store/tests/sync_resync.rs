//! The full resync decision is based on what the server previously knew and on the server's reason for resetting the cursor.

#![cfg(test)]

mod common;

use common::ops::count_rows;
use common::*;
use kinige_crypto::Dek;
use kinige_crypto::envelope::peek;
use kinige_crypto::header::Header;
use kinige_crypto::secret::DekKey;
use kinige_domain::groups::INBOX_ID;
use kinige_store::{BindingStage, OutboxEntry, PullPage, PulledEnvelope, Store};
use std::path::Path;
use uuid::Uuid;

const OLD: u64 = 37;
const NEW: u64 = 371;
const ACCOUNT: &str = "a3a8e757-146e-41e5-a7a0-bbff1f1a6c21";

fn store(dir: &Path) -> Store {
    let store = open_without_mirror(dir);
    let key = Dek::new(1, DekKey::from_bytes([0x37; 32])).unwrap();
    store.bind_sync_for_test(ACCOUNT, key, OLD).unwrap();
    store
}

fn header(row: &OutboxEntry) -> Header {
    Header::parse(peek(&row.envelope).unwrap().header).unwrap()
}

fn row_for(store: &Store, id: &str) -> Option<OutboxEntry> {
    store
        .sync_outbox(50)
        .unwrap()
        .into_iter()
        .find(|row| header(row).id == id)
}

fn page(
    generation: u64,
    after: i64,
    next: i64,
    epoch: i64,
    items: Vec<PulledEnvelope>,
) -> PullPage {
    PullPage {
        generation,
        after,
        next,
        head: next,
        epoch,
        items,
    }
}

fn synced_note(store: &Store, text: &str, seq: i64) -> String {
    let now = moscow(T0);
    let note = store.send_message(INBOX_ID, text, &now).unwrap();
    let row = row_for(store, &note.id).unwrap();
    store.record_sync_ack(OLD, &row.op_id, seq).unwrap();
    let after = store.sync_position().unwrap().unwrap().cursor;
    store
        .apply_sync_page(page(OLD, after, seq, 0, vec![]), &now)
        .unwrap();
    assert!(row_for(store, &note.id).is_none());
    note.id
}

fn finish(store: &Store) {
    while store.queue_binding_batch(10, &moscow(T0 + MINUTE)).unwrap() != BindingStage::Complete {}
}

fn exists(dir: &Path, id: &str) -> bool {
    raw(dir)
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM message WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn a_stale_cursor_quarantines_a_known_missing_note_and_keeps_a_never_sent_note_for_push() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let known = synced_note(&store, "Known before compaction", 7);
    let now = moscow(T0 + MINUTE);
    store
        .edit_message(&known, "New local version of the known note", &now)
        .unwrap();
    let never = store.send_message(INBOX_ID, "Never sent", &now).unwrap();
    let pending = row_for(&store, &never.id).unwrap();
    let old = store.sync_position().unwrap().unwrap();
    store.restart_sync_pull(old, OLD, 1, true, vec![]).unwrap();
    assert!(store.sync_outbox(20).unwrap().is_empty());
    store
        .apply_sync_page(page(OLD, 0, 7, 1, vec![]), &now)
        .unwrap();
    finish(&store);
    assert!(!exists(dir.path(), &known));
    assert!(exists(dir.path(), &never.id));
    let saved: String = raw(dir.path()).query_row(
        "SELECT CAST(payload AS TEXT) FROM quarantine WHERE entity_id = ?1 AND reason = 'stale'", [&known], |r| r.get(0),
    ).unwrap();
    assert!(saved.contains("New local version of the known note"));
    assert!(row_for(&store, &known).is_none());
    let got = row_for(&store, &never.id).unwrap();
    assert_eq!(got.op_id, pending.op_id);
    assert_eq!(got.envelope, pending.envelope);
}

#[test]
fn a_new_generation_restores_previously_confirmed_notes_and_reuses_unconfirmed_ciphertext() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let known = synced_note(&store, "Lost in server backup restore", 7);
    let now = moscow(T0 + MINUTE);
    let never = store
        .send_message(INBOX_ID, "Still waiting to push", &now)
        .unwrap();
    let pending = row_for(&store, &never.id).unwrap();
    let original = store.sync_position().unwrap().unwrap();
    let lineage = vec![(OLD, 0), (NEW, T0)];
    store
        .restart_sync_pull(original, NEW, 0, false, lineage.clone())
        .unwrap();
    assert_eq!(store.sync_lineage().unwrap(), lineage);
    store.record_sync_ack(OLD, &pending.op_id, 8).unwrap();
    store
        .apply_sync_page(page(NEW, 0, 0, 0, vec![]), &now)
        .unwrap();
    finish(&store);
    assert!(exists(dir.path(), &known));
    assert!(row_for(&store, &known).is_some());
    assert_eq!(count_rows(dir.path(), "quarantine"), 0);
    let got = row_for(&store, &never.id).unwrap();
    assert_eq!(got.op_id, pending.op_id);
    assert_eq!(got.envelope, pending.envelope);
}

#[test]
fn a_compaction_during_generation_resync_preserves_known_absent_notes_in_quarantine() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let missing = synced_note(&store, "Missing and once known", 4);
    let unknown = synced_note(&store, "On the server in a format we cannot open", 5);
    let now = moscow(T0 + MINUTE);
    let original = store.sync_position().unwrap().unwrap();
    store
        .restart_sync_pull(original, NEW, 8, false, vec![(OLD, 0), (NEW, T0)])
        .unwrap();
    let remote = PulledEnvelope {
        seq: 2,
        entity: "message".into(),
        id: unknown.clone(),
        op: Uuid::new_v4().to_string(),
        envelope: vec![2],
    };
    store
        .apply_sync_page(page(NEW, 0, 2, 9, vec![remote]), &now)
        .unwrap();
    finish(&store);
    assert!(!exists(dir.path(), &missing));
    assert!(row_for(&store, &missing).is_none());
    assert!(exists(dir.path(), &unknown));
    assert!(row_for(&store, &unknown).is_none());
    assert_eq!(count_rows(dir.path(), "quarantine"), 1);
    assert_eq!(count_rows(dir.path(), "pending_unknown"), 1);
}
