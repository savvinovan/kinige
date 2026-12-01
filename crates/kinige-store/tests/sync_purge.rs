//! Bound deletion is deferred until confirmation. A restore can preserve the complete entry and then its children.

#![cfg(test)]

#[path = "sync_purge/archive_actions.rs"]
mod archive_actions;
mod common;
#[path = "sync_purge/rejections.rs"]
mod rejections;

use common::old_db::downgrade_to;
use common::ops::count_rows;
use common::*;
use kinige_crypto::header::Kind;
use kinige_crypto::secret::DekKey;
use kinige_crypto::{AccountId, Dek, Operation, open_operation};
use kinige_domain::groups::INBOX_ID;
use kinige_store::{BindingStage, OutboxEntry, PullPage, PulledEnvelope, Store};
use std::path::Path;

const ACCOUNT: &str = "75023b9e-9c65-4e8b-940e-0266fbb26099";
const GENERATION: u64 = 19;

fn dek() -> Dek {
    Dek::new(1, DekKey::from_bytes([0x19; 32])).unwrap()
}

fn opened(row: &OutboxEntry) -> Operation {
    open_operation(&row.envelope, &AccountId::parse(ACCOUNT).unwrap(), &dek()).unwrap()
}

fn page(after: i64, next: i64, head: i64, items: Vec<PulledEnvelope>) -> PullPage {
    PullPage {
        generation: GENERATION,
        after,
        next,
        head,
        epoch: 0,
        items,
    }
}

fn item(seq: i64, row: OutboxEntry) -> PulledEnvelope {
    let op = opened(&row);
    PulledEnvelope {
        seq,
        entity: op.header.entity,
        id: op.header.id,
        op: op.header.op,
        envelope: row.envelope,
    }
}

fn photo(store: &Store, dir: &Path) -> (String, String) {
    let source = dir.join("synthetic-photo.png");
    std::fs::write(&source, common::attach::png(64, 48)).unwrap();
    let now = moscow(T0);
    let draft = store.attach_path(INBOX_ID, &source, &now).unwrap();
    let sent = store
        .send_entry(
            INBOX_ID,
            "A photo entry",
            None,
            std::slice::from_ref(&draft.id),
            &now,
        )
        .unwrap();
    (sent.id, draft.id)
}

fn bound(dir: &Path) -> Store {
    let store = open_without_mirror(dir);
    store
        .bind_sync_for_test(ACCOUNT, dek(), GENERATION)
        .unwrap();
    store
}

fn pending_purges(store: &Store) -> Vec<Operation> {
    store
        .sync_outbox(20)
        .unwrap()
        .iter()
        .map(opened)
        .filter(|op| op.header.kind == Kind::Purged)
        .collect()
}

fn begin(store: &Store) {
    store.install_sync_key(ACCOUNT, dek()).unwrap();
    store.start_binding_generation(GENERATION, 0).unwrap();
}

fn finish(store: &Store, now: &kinige_store::Now) {
    while store.queue_binding_batch(10, now).unwrap() != BindingStage::Complete {}
}

#[test]
fn a_bound_purge_follows_the_pull_and_confirms_children_only_after_the_parent() {
    let dir = tempfile::tempdir().unwrap();
    let store = bound(dir.path());
    let (entry, image) = photo(&store, dir.path());
    let stored = dir.path().join("attachments").join(format!("{image}.png"));
    let now = moscow(T0 + MINUTE);
    store.delete_message(&entry, &now).unwrap();
    store.purge_message(&entry, &now).unwrap();
    assert!(pending_purges(&store).is_empty());
    assert_eq!(count_rows(dir.path(), "message"), 1);
    assert_eq!(store.queue_sync_purges(GENERATION, &now).unwrap(), 0);
    store.apply_sync_page(page(0, 0, 0, vec![]), &now).unwrap();
    assert_eq!(store.queue_sync_purges(GENERATION, &now).unwrap(), 1);
    let purges = pending_purges(&store);
    assert_eq!(purges.len(), 1);
    assert_eq!(purges[0].header.id, entry);
    assert_eq!(store.queue_sync_purges(GENERATION, &now).unwrap(), 0);
    store
        .record_sync_ack(GENERATION, &purges[0].header.op, 4)
        .unwrap();
    assert_eq!(count_rows(dir.path(), "message"), 0);
    assert_eq!(count_rows(dir.path(), "attachment"), 0);
    assert!(stored.exists(), "the child file is held until its own ack");
    assert_eq!(store.queue_sync_purges(GENERATION, &now).unwrap(), 1);
    let purges = pending_purges(&store);
    assert_eq!(purges[0].header.id, image);
    assert!(purges[0].header.blob.is_some());
    store
        .record_sync_ack(GENERATION, &purges[0].header.op, 5)
        .unwrap();
    store.sweep_attachments(&now).unwrap();
    assert!(!stored.exists());
    let row: (bool, Option<String>, Option<String>) = raw(dir.path()).query_row(
        "SELECT confirmed, cascade_of, held FROM tombstone WHERE entity = 'attachment' AND id = ?1",
        [&image], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).unwrap();
    assert_eq!(row, (true, None, None));
}

#[test]
fn a_new_generation_resubmits_the_confirmed_parent_before_the_saved_child() {
    let dir = tempfile::tempdir().unwrap();
    let store = bound(dir.path());
    let (entry, image) = photo(&store, dir.path());
    let now = moscow(T0 + MINUTE);
    store.delete_message(&entry, &now).unwrap();
    store.purge_message(&entry, &now).unwrap();
    store.apply_sync_page(page(0, 0, 0, vec![]), &now).unwrap();
    store.queue_sync_purges(GENERATION, &now).unwrap();
    let parent = pending_purges(&store).pop().unwrap();
    store
        .record_sync_ack(GENERATION, &parent.header.op, 4)
        .unwrap();
    store.queue_sync_purges(GENERATION, &now).unwrap();
    let child = pending_purges(&store).pop().unwrap();
    store
        .record_sync_ack(GENERATION, &child.header.op, 5)
        .unwrap();
    let restored = GENERATION + 1;
    let position = store.sync_position().unwrap().unwrap();
    store
        .restart_sync_pull(
            position,
            restored,
            0,
            false,
            vec![(GENERATION, 0), (restored, T0)],
        )
        .unwrap();
    store
        .apply_sync_page(
            PullPage {
                generation: restored,
                ..page(0, 0, 0, vec![])
            },
            &now,
        )
        .unwrap();
    finish(&store, &now);
    let batch = pending_purges(&store);
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].header.id, entry);
    assert_eq!(batch[0].header.op, parent.header.op);
    store
        .record_sync_ack(restored, &parent.header.op, 1)
        .unwrap();
    let batch = pending_purges(&store);
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].header.id, image);
    assert_eq!(batch[0].header.op, child.header.op);
}

#[test]
fn a_restore_before_the_purge_ack_preserves_the_entry_and_file_in_quarantine() {
    let dir = tempfile::tempdir().unwrap();
    let store = bound(dir.path());
    let (entry, image) = photo(&store, dir.path());
    let now = moscow(T0 + MINUTE);
    store.delete_message(&entry, &now).unwrap();
    store.purge_message(&entry, &now).unwrap();
    store.apply_sync_page(page(0, 0, 0, vec![]), &now).unwrap();
    store.queue_sync_purges(GENERATION, &now).unwrap();
    let delete = pending_purges(&store).pop().unwrap();
    store
        .restore_message(&entry, &moscow(T0 + 2 * MINUTE))
        .unwrap();
    store
        .record_sync_ack(GENERATION, &delete.header.op, 4)
        .unwrap();
    assert_eq!(count_rows(dir.path(), "message"), 0);
    assert_eq!(count_rows(dir.path(), "quarantine"), 2);
    let saved: String = raw(dir.path()).query_row(
        "SELECT CAST(payload AS TEXT) FROM quarantine WHERE entity = 'message' AND entity_id = ?1 AND reason = 'purged'",
        [&entry], |r| r.get(0),
    ).unwrap();
    let record: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let groups =
        kinige_domain::groups::parse_groups_raw(record["groups_raw"].as_str().unwrap()).unwrap();
    assert_eq!(groups["deleted"].get(), r#"{"deleted_at":null}"#);
    assert!(
        dir.path()
            .join("attachments")
            .join(format!("{image}.png"))
            .exists()
    );
}

#[test]
fn a_different_snapshot_in_a_push_reply_does_not_delete_the_local_record() {
    let dir = tempfile::tempdir().unwrap();
    let store = bound(dir.path());
    let now = moscow(T0 + MINUTE);
    let note = store
        .send_message(INBOX_ID, "Kept until authenticated", &now)
        .unwrap();
    store.delete_message(&note.id, &now).unwrap();
    store.purge_message(&note.id, &now).unwrap();
    store.apply_sync_page(page(0, 0, 0, vec![]), &now).unwrap();
    store.queue_sync_purges(GENERATION, &now).unwrap();
    let purge = pending_purges(&store).pop().unwrap();
    let mut bare_snapshot = purge.header.purged_of.unwrap();
    bare_snapshot.insert("unknown".into(), bare_snapshot["deleted"].clone());
    store
        .record_sync_ack_with_snapshot(GENERATION, &purge.header.op, 3, Some(bare_snapshot), &now)
        .unwrap();
    assert_eq!(count_rows(dir.path(), "message"), 1);
    assert_eq!(count_rows(dir.path(), "tombstone"), 0);
}

#[test]
fn a_restored_parent_received_during_first_binding_lifts_a_legacy_cascade_and_restores_the_child() {
    let local_dir = tempfile::tempdir().unwrap();
    let peer_dir = tempfile::tempdir().unwrap();
    let local = open_without_mirror(local_dir.path());
    let (entry, image) = photo(&local, local_dir.path());
    drop(local);
    downgrade_to(local_dir.path(), 11);
    std::fs::copy(db_path(local_dir.path()), db_path(peer_dir.path())).unwrap();
    let local = open_without_mirror(local_dir.path());
    let peer = open_without_mirror(peer_dir.path());
    let old = moscow(T0 + MINUTE);
    local.delete_message(&entry, &old).unwrap();
    local.purge_message(&entry, &old).unwrap();
    drop(local);
    downgrade_to(local_dir.path(), 11);

    begin(&peer);
    let now = moscow(T0 + 3 * MINUTE);
    peer.apply_sync_page(page(0, 0, 0, vec![]), &now).unwrap();
    finish(&peer, &now);
    peer.delete_message(&entry, &moscow(T0 + 2 * MINUTE))
        .unwrap();
    peer.restore_message(&entry, &now).unwrap();
    let mut queued = peer.sync_outbox(20).unwrap();
    let restored = queued.pop().unwrap();
    assert_eq!(opened(&restored).header.id, entry);
    let child = queued
        .into_iter()
        .find(|row| opened(row).header.id == image)
        .unwrap();
    let local = open_without_mirror(local_dir.path());
    begin(&local);
    local
        .apply_sync_page(page(0, 1, 2, vec![item(1, child)]), &now)
        .unwrap();
    assert_eq!(count_rows(local_dir.path(), "attachment"), 0);
    let held: Option<String> = raw(local_dir.path())
        .query_row(
            "SELECT held FROM tombstone WHERE entity = 'attachment' AND id = ?1",
            [&image],
            |r| r.get(0),
        )
        .unwrap();
    assert!(held.is_some());
    local
        .apply_sync_page(page(1, 2, 2, vec![item(2, restored)]), &now)
        .unwrap();
    finish(&local, &now);
    assert_eq!(count_rows(local_dir.path(), "tombstone"), 0);
    assert_eq!(count_rows(local_dir.path(), "quarantine"), 0);
    let view = &local
        .list_messages(INBOX_ID, None, 10, &now)
        .unwrap()
        .messages[0];
    assert_eq!(view.id, entry);
    assert_eq!(view.attachments[0].id, image);
    assert_eq!(
        (view.attachments[0].width, view.attachments[0].height),
        (Some(64), Some(48))
    );
}
