//! Deferred ciphertext is replayed once a key becomes available, without moving the pull cursor.

#![cfg(test)]

mod common;

use common::ops::count_rows;
use common::*;
use kinige_crypto::secret::DekKey;
use kinige_crypto::{AccountId, Dek, open_operation};
use kinige_domain::groups::INBOX_ID;
use kinige_store::{PullPage, PulledEnvelope};

#[test]
fn replay_after_the_keys_are_available_matches_an_ordinary_pull() {
    let account_id = "a261e4bf-bae7-4845-bfe9-9eea4e4cd15a";
    let account = AccountId::parse(account_id).unwrap();
    let key = |id| Dek::new(id, DekKey::from_bytes([id as u8; 32])).unwrap();
    let generation = 9;
    let source_dir = tempfile::tempdir().unwrap();
    let source = open_without_mirror(source_dir.path());
    source
        .bind_sync_for_test(account_id, key(2), generation)
        .unwrap();
    let now = moscow(T0);
    let note = source
        .send_message(INBOX_ID, "Held until available", &now)
        .unwrap();
    let made = source.sync_outbox(8).unwrap().pop().unwrap();
    let op = open_operation(&made.envelope, &account, &key(2)).unwrap();

    let destination_dir = tempfile::tempdir().unwrap();
    let destination = open_without_mirror(destination_dir.path());
    destination
        .bind_sync_for_test(account_id, key(1), generation)
        .unwrap();
    let page = PullPage {
        generation,
        after: 0,
        next: 9,
        head: 9,
        epoch: 0,
        items: vec![PulledEnvelope {
            seq: 4,
            entity: op.header.entity,
            id: op.header.id,
            op: made.op_id,
            envelope: made.envelope,
        }],
    };
    assert_eq!(
        destination
            .apply_sync_page(page, &now)
            .unwrap()
            .pending_unknown,
        1
    );
    assert_eq!(count_rows(destination_dir.path(), "message"), 0);
    assert_eq!(
        destination
            .replay_pending_sync(0, 8, &now)
            .unwrap()
            .last_seq,
        Some(4)
    );
    assert_eq!(count_rows(destination_dir.path(), "pending_unknown"), 1);

    destination
        .bind_sync_for_test(account_id, key(2), generation)
        .unwrap();
    let report = destination.replay_pending_sync(0, 8, &now).unwrap();
    assert_eq!(report.pull.applied, 1);
    assert_eq!(destination.sync_position().unwrap().unwrap().cursor, 9);
    assert_eq!(count_rows(destination_dir.path(), "pending_unknown"), 0);
    let feed = destination.list_messages(INBOX_ID, None, 10, &now).unwrap();
    assert_eq!(
        (
            feed.messages[0].id.as_str(),
            feed.messages[0].body_md.as_str()
        ),
        (note.id.as_str(), note.body_md.as_str())
    );
}
