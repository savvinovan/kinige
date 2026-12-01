//! Regression tests for slice 11 review hardening (clock repair of purges, restore/purge outbox ordering,
//! chat purge child cleanup, bound attachment `deleted.sv` check, and damaged `hlc_json` isolation).

#![cfg(test)]

mod common;

use common::ops::count_rows;
use common::*;
use kinige_crypto::header::{Header, Kind};
use kinige_crypto::secret::DekKey;
use kinige_crypto::{AccountId, Dek, Operation, open_operation, seal_operation};
use kinige_domain::groups::INBOX_ID;
use kinige_store::{OutboxEntry, PullPage, PulledEnvelope, Store, StoreError};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::Path;
use uuid::Uuid;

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

fn bound_store(dir: &Path) -> (Store, std::path::PathBuf) {
    let store = open_without_mirror(dir);
    store
        .bind_sync_for_test(ACCOUNT, dek(), GENERATION)
        .unwrap();
    store
        .apply_sync_page(page(0, 0, 0, Vec::new()), &moscow(T0))
        .unwrap();
    (store, dir.join("kinige.db"))
}

#[test]
fn clock_repair_rebuilds_purged_operation_without_unique_constraint_failure() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _db) = bound_store(dir.path());
    // Write and purge with a clock skewed far into the future, then repair after the clock is fixed.
    let skewed = T0 + 3_600_000;
    let sent = store
        .send_message(INBOX_ID, "hello", &moscow(skewed))
        .unwrap();
    store
        .delete_message(&sent.id, &moscow(skewed + 1_000))
        .unwrap();
    store
        .purge_message(&sent.id, &moscow(skewed + 2_000))
        .unwrap();
    assert_eq!(
        store
            .queue_sync_purges(GENERATION, &moscow(skewed + 2_000))
            .unwrap(),
        1
    );

    let purge_row = store
        .sync_record_outbox(10)
        .unwrap()
        .into_iter()
        .find(|row| opened(row).header.kind == Kind::Purged)
        .expect("purged row");
    let old_op = purge_row.op_id.clone();

    store
        .record_sync_clock_refusal(GENERATION, &old_op, &moscow(skewed + 3_000))
        .unwrap();
    let repaired = store
        .repair_refused_clock(GENERATION, &moscow(T0 + 3_000))
        .unwrap();
    assert_eq!(repaired, 1);

    let new_purge = store
        .sync_record_outbox(10)
        .unwrap()
        .into_iter()
        .find(|row| opened(row).header.kind == Kind::Purged)
        .expect("rebuilt purged row");
    assert_ne!(new_purge.op_id, old_op);
}

#[test]
fn restore_after_queued_purge_sorts_upsert_before_purged_in_outbox() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _db) = bound_store(dir.path());
    let sent = store
        .send_message(INBOX_ID, "keep me", &moscow(T0))
        .unwrap();
    store.delete_message(&sent.id, &moscow(T0 + 1_000)).unwrap();
    let existing = store.sync_record_outbox(10).unwrap();
    for (idx, row) in existing.iter().enumerate() {
        store
            .record_sync_ack(GENERATION, &row.op_id, (idx + 1) as i64)
            .unwrap();
    }
    store.purge_message(&sent.id, &moscow(T0 + 2_000)).unwrap();
    assert_eq!(
        store
            .queue_sync_purges(GENERATION, &moscow(T0 + 2_000))
            .unwrap(),
        1
    );
    store
        .restore_message(&sent.id, &moscow(T0 + 3_000))
        .unwrap();

    let batch = store.sync_record_outbox(10).unwrap();
    let kinds: Vec<Kind> = batch.iter().map(|row| opened(row).header.kind).collect();
    assert_eq!(kinds, vec![Kind::Upsert, Kind::Purged]);
}

#[test]
fn confirmed_chat_purge_without_preserve_cleans_child_messages_into_cascade_tombstones() {
    let dir = tempfile::tempdir().unwrap();
    let (store, db) = bound_store(dir.path());
    let chat = store.create_chat("Temp", None, &moscow(T0)).unwrap();
    let msg = store
        .send_message(&chat.id, "inside chat", &moscow(T0 + 1_000))
        .unwrap();
    let existing = store.sync_record_outbox(10).unwrap();
    for (idx, row) in existing.iter().enumerate() {
        store
            .record_sync_ack(GENERATION, &row.op_id, (idx + 1) as i64)
            .unwrap();
    }

    let conn = Connection::open(&db).unwrap();
    let chat_hlc: String = conn
        .query_row("SELECT hlc_json FROM chat WHERE id = ?1", [&chat.id], |r| {
            r.get(0)
        })
        .unwrap();
    let chat_groups: serde_json::Value = serde_json::from_str(&chat_hlc).unwrap();
    let mut snapshot = BTreeMap::new();
    for (group, value) in chat_groups.as_object().unwrap() {
        snapshot.insert(group.clone(), value["h"].as_str().unwrap().to_string());
    }
    snapshot.insert(
        "deleted".to_string(),
        format!(
            "{:013}-00000-ffffffff-ffff-4fff-8fff-ffffffffffff",
            T0 + 9_000
        ),
    );
    let header = Header {
        entity: "chat".into(),
        id: chat.id.clone(),
        op: Uuid::new_v4().to_string(),
        kind: Kind::Purged,
        groups: BTreeMap::new(),
        purged_of: Some(snapshot),
        blob: None,
    };
    let bytes = seal_operation(
        &AccountId::parse(ACCOUNT).unwrap(),
        &dek(),
        &Operation {
            header: header.clone(),
            groups: BTreeMap::new(),
        },
    )
    .unwrap();
    let pulled = PulledEnvelope {
        seq: 10,
        entity: "chat".into(),
        id: chat.id.clone(),
        op: header.op,
        envelope: bytes,
    };
    store
        .apply_sync_page(page(0, 10, 10, vec![pulled]), &moscow(T0 + 9_500))
        .unwrap();

    assert_eq!(
        count_rows(dir.path(), "message"),
        0,
        "no orphaned child message"
    );
    assert_eq!(count_rows(dir.path(), "chat"), 1, "only Inbox remains");
    let held_parent: Option<String> = conn
        .query_row(
            "SELECT cascade_of FROM tombstone WHERE entity = 'message' AND id = ?1 AND confirmed = 0",
            [&msg.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(held_parent.as_deref(), Some(chat.id.as_str()));
}

#[test]
fn bound_purge_rejects_unsupported_attachment_deleted_sv_and_skips_damaged_rows() {
    let dir = tempfile::tempdir().unwrap();
    let (store, db) = bound_store(dir.path());
    let img = dir.path().join("p.png");
    std::fs::write(&img, common::attach::png(2, 2)).unwrap();
    let tile = store.attach_path(INBOX_ID, &img, &moscow(T0)).unwrap();
    let with_att = store
        .send_entry(
            INBOX_ID,
            "with pic",
            None,
            std::slice::from_ref(&tile.id),
            &moscow(T0 + 100),
        )
        .unwrap();
    let damaged = store
        .send_message(INBOX_ID, "damaged", &moscow(T0 + 200))
        .unwrap();
    let healthy = store
        .send_message(INBOX_ID, "healthy", &moscow(T0 + 300))
        .unwrap();

    store
        .delete_message(&with_att.id, &moscow(T0 + 1_000))
        .unwrap();
    store
        .delete_message(&damaged.id, &moscow(T0 + 1_100))
        .unwrap();
    store
        .delete_message(&healthy.id, &moscow(T0 + 1_200))
        .unwrap();

    let conn = Connection::open(&db).unwrap();
    conn.execute(
        "UPDATE attachment SET hlc_json = json_set(hlc_json, '$.deleted', json('{\"h\":\"0000000003000-00000-00000000-0000-4000-8000-000000000001\",\"sv\":99}')) WHERE id = ?1",
        [&tile.id],
    )
    .unwrap();
    conn.execute(
        "UPDATE message SET hlc_json = '{}' WHERE id = ?1",
        [&damaged.id],
    )
    .unwrap();

    assert!(matches!(
        store.purge_message(&with_att.id, &moscow(T0 + 2_000)),
        Err(StoreError::ReadOnly)
    ));
    store
        .purge_message(&healthy.id, &moscow(T0 + 2_000))
        .unwrap();
    let future = moscow(T0 + 32 * 86_400_000);
    let queued = store.queue_sync_purges(GENERATION, &future).unwrap();
    assert_eq!(queued, 1, "only healthy message is queued");
}
