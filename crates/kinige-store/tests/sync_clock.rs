//! The receipt that authorizes clock correction is tied to one immutable operation.

#![cfg(test)]

mod common;

use common::*;
use kinige_crypto::Dek;
use kinige_crypto::envelope::peek;
use kinige_crypto::header::Header;
use kinige_crypto::secret::DekKey;
use kinige_domain::groups::INBOX_ID;
use kinige_domain::hlc;

#[test]
fn clock_refusal_survives_restart_without_changing_the_bytes_or_trusting_the_local_stamp() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    let account = "d74c71a6-4ef8-460d-9c42-123c70daaa6e";
    let dek = Dek::new(1, DekKey::from_bytes([4; 32])).unwrap();
    store.bind_sync_for_test(account, dek, 9).unwrap();
    let written = moscow(T0 + 2 * hlc::SKEW_MAX_MS as i64);
    let _ = store
        .send_message(INBOX_ID, "Synthetic mistimed entry", &written)
        .unwrap();
    let op = store.sync_outbox(10).unwrap().pop().unwrap();
    let original = Header::parse(peek(&op.envelope).unwrap().header).unwrap();
    let mark = || {
        raw(dir.path())
            .query_row(
                "SELECT skew_observed_at FROM change_outbox WHERE op_id = ?1",
                [&op.op_id],
                |r| r.get::<_, Option<i64>>(0),
            )
            .unwrap()
    };
    store
        .record_sync_clock_refusal(8, &op.op_id, &written)
        .unwrap();
    assert_eq!(mark(), None);
    store
        .record_sync_clock_refusal(9, &op.op_id, &written)
        .unwrap();
    assert_eq!(mark(), Some(written.ms));
    assert_eq!(store.sync_peer_clock_ahead(&moscow(T0)).unwrap(), 0);
    drop(store);

    let store = open_without_mirror(dir.path());
    let after = store.sync_outbox(10).unwrap().pop().unwrap();
    assert_eq!(after.op_id, op.op_id);
    assert_eq!(after.envelope, op.envelope);
    assert_eq!(mark(), Some(written.ms));
    store
        .record_sync_clock_refusal(9, &op.op_id, &moscow(T0))
        .unwrap();
    assert_eq!(mark(), Some(written.ms));
    store.record_sync_ack(9, &op.op_id, 1).unwrap();
    assert_eq!(mark(), None);
    let floor = original
        .groups
        .values()
        .map(|stamp| hlc::parse(&stamp.h).unwrap().0.l)
        .max()
        .unwrap();
    assert_eq!(
        store.sync_peer_clock_ahead(&moscow(T0)).unwrap(),
        floor - T0 as u64
    );
}

#[test]
fn a_far_ahead_authenticated_stamp_drives_the_warning_without_poisoning_the_local_clock() {
    let local_dir = tempfile::tempdir().unwrap();
    let remote_dir = tempfile::tempdir().unwrap();
    let local = open_without_mirror(local_dir.path());
    let remote = open_without_mirror(remote_dir.path());
    let account = "d74c71a6-4ef8-460d-9c42-123c70daaa6e";
    let dek = Dek::new(1, DekKey::from_bytes([4; 32])).unwrap();
    local.bind_sync_for_test(account, dek.clone(), 9).unwrap();
    remote.bind_sync_for_test(account, dek, 9).unwrap();
    let local_now = moscow(T0);
    let remote_now = moscow(T0 + 3 * hlc::SKEW_MAX_MS as i64);
    let note = remote
        .send_message(INBOX_ID, "Synthetic peer note", &remote_now)
        .unwrap();
    let op = remote.sync_outbox(10).unwrap().pop().unwrap();
    let before = ops::clock(local_dir.path());
    let report = local
        .apply_sync_page(
            kinige_store::PullPage {
                generation: 9,
                after: 0,
                next: 1,
                head: 1,
                epoch: 0,
                items: vec![kinige_store::PulledEnvelope {
                    seq: 1,
                    entity: "message".into(),
                    id: note.id,
                    op: op.op_id,
                    envelope: op.envelope,
                }],
            },
            &local_now,
        )
        .unwrap();
    assert_eq!(report.applied, 1);
    assert!(report.clock_ahead_ms > hlc::SKEW_MAX_MS);
    assert_eq!(
        local.sync_peer_clock_ahead(&local_now).unwrap(),
        report.clock_ahead_ms
    );
    assert_eq!(ops::clock(local_dir.path()), before);
}

#[test]
fn after_clock_correction_only_definite_rejections_get_new_stamps_and_operation_ids() {
    use kinige_crypto::{AccountId, open_operation};
    use serde_json::Value;

    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    let account = "d74c71a6-4ef8-460d-9c42-123c70daaa6e";
    let account_id = AccountId::parse(account).unwrap();
    let dek = Dek::new(1, DekKey::from_bytes([4; 32])).unwrap();
    store.bind_sync_for_test(account, dek.clone(), 9).unwrap();
    let good = moscow(T0);
    let wrong = moscow(T0 + 3 * hlc::SKEW_MAX_MS as i64);
    let corrected = moscow(T0 + MINUTE);
    let note = store
        .send_message(INBOX_ID, "Confirmed note", &good)
        .unwrap();
    let confirmed = store.sync_outbox(10).unwrap().pop().unwrap();
    let opened = |bytes| open_operation(bytes, &account_id, &dek).unwrap();
    let confirmed_op = opened(&confirmed.envelope);
    let confirmed_body = &confirmed_op.header.groups["body"].h;
    store.record_sync_ack(9, &confirmed.op_id, 1).unwrap();
    store
        .apply_sync_page(
            kinige_store::PullPage {
                generation: 9,
                after: 0,
                next: 1,
                head: 1,
                epoch: 0,
                items: vec![],
            },
            &good,
        )
        .unwrap();
    let waiting = store
        .send_message(INBOX_ID, "A separate unconfirmed note", &good)
        .unwrap();
    let safe = store.sync_outbox(10).unwrap().pop().unwrap();
    assert_eq!(opened(&safe.envelope).header.id, waiting.id);

    store
        .edit_message(&note.id, "First mistimed edit", &wrong)
        .unwrap();
    store
        .edit_message(&note.id, "Latest mistimed edit", &wrong)
        .unwrap();
    store
        .set_message_reaction(&note.id, "⭐", true, &wrong)
        .unwrap();
    let pending = store.sync_outbox(20).unwrap();
    let prior = pending
        .iter()
        .filter(|op| op.op_id != safe.op_id)
        .map(|op| {
            store
                .record_sync_clock_refusal(9, &op.op_id, &wrong)
                .unwrap();
            op.op_id.clone()
        })
        .collect::<Vec<_>>();
    assert_eq!(prior.len(), 5);
    assert_eq!(store.repair_refused_clock(9, &wrong).unwrap(), 0);
    assert_eq!(store.repair_refused_clock(8, &corrected).unwrap(), 0);
    assert_eq!(
        store.repair_refused_clock(9, &corrected).unwrap(),
        prior.len()
    );
    let rebuilt = store.sync_outbox(20).unwrap();
    assert_eq!(rebuilt.len(), pending.len());
    assert!(rebuilt.iter().all(|op| !prior.contains(&op.op_id)));
    let original = rebuilt.iter().find(|op| op.op_id == safe.op_id).unwrap();
    assert_eq!(original.envelope, safe.envelope);
    let operations = rebuilt
        .iter()
        .filter(|op| op.op_id != safe.op_id)
        .map(|op| opened(&op.envelope))
        .collect::<Vec<_>>();
    let latest = operations
        .iter()
        .filter(|op| op.header.id == note.id)
        .find(|op| op.groups.contains_key("reactions"))
        .unwrap();
    let group_h = &latest.header.groups["reactions"].h;
    let reactions: Value = serde_json::from_str(&latest.groups["reactions"]).unwrap();
    assert_eq!(reactions["items"][0]["h"], *group_h);
    let body: Value = serde_json::from_str(&latest.groups["body"]).unwrap();
    assert_eq!(body["body_md"], "Latest mistimed edit");
    assert_eq!(body["base"], *confirmed_body);
    let body_stamp = &latest.header.groups["body"].h;
    assert!(
        body["vv"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h.as_str() == Some(body_stamp))
    );
    assert_eq!(
        latest.header.groups["core"].h,
        confirmed_op.header.groups["core"].h
    );
    for op in &operations {
        assert!(op.header.groups.values().all(
            |group| hlc::parse(&group.h).unwrap().0.l < corrected.ms as u64 + hlc::SKEW_MAX_MS
        ));
    }
    let visible = store.list_messages(INBOX_ID, None, 10, &corrected).unwrap();
    let actual = visible
        .messages
        .iter()
        .find(|view| view.id == note.id)
        .unwrap();
    assert_eq!(actual.created_at, note.created_at);
    assert_eq!(actual.body_md, "Latest mistimed edit");
    assert_eq!(store.repair_refused_clock(9, &corrected).unwrap(), 0);
}
