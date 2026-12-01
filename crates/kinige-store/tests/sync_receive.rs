//! Pull applies authenticated groups and the cursor together, including pages with unknown or malformed envelopes.

#![cfg(test)]

mod common;

use common::ops::count_rows;
use common::*;
use kinige_crypto::envelope;
use kinige_crypto::secret::DekKey;
use kinige_crypto::{AccountId, Dek, Operation, open_operation, seal_operation};
use kinige_domain::groups::INBOX_ID;
use kinige_store::{PullPage, PulledEnvelope, Store};
use std::path::Path;
use uuid::Uuid;

const ACCOUNT: &str = "617ea144-e6ee-4682-b232-4cd50450f83a";
const GENERATION: u64 = 1;

fn account() -> AccountId {
    AccountId::parse(ACCOUNT).unwrap()
}

fn key(id: u32) -> Dek {
    Dek::new(id, DekKey::from_bytes([0x42; 32])).unwrap()
}

fn journal(dir: &Path) -> Store {
    let store = open_without_mirror(dir);
    store
        .bind_sync_for_test(ACCOUNT, key(1), GENERATION)
        .unwrap();
    store
}

fn pending(store: &Store) -> Vec<Operation> {
    store
        .sync_outbox(64)
        .unwrap()
        .iter()
        .map(|row| open_operation(&row.envelope, &account(), &key(1)).unwrap())
        .collect()
}

fn reported(seq: i64, op: &Operation, bytes: Vec<u8>) -> PulledEnvelope {
    PulledEnvelope {
        seq,
        entity: op.header.entity.clone(),
        id: op.header.id.clone(),
        op: op.header.op.clone(),
        envelope: bytes,
    }
}

fn page(after: i64, next: i64, items: Vec<PulledEnvelope>) -> PullPage {
    PullPage {
        generation: GENERATION,
        after,
        next,
        head: next,
        epoch: 0,
        items,
    }
}

fn cursor(dir: &Path) -> Option<String> {
    raw(dir)
        .query_row(
            "SELECT value FROM sync_state WHERE key = 'cursor'",
            [],
            |r| r.get(0),
        )
        .ok()
}

#[test]
fn a_page_rebuilds_entry_attachment_reaction_and_search_columns_on_another_store() {
    let first_dir = tempfile::tempdir().unwrap();
    let second_dir = tempfile::tempdir().unwrap();
    let sender = journal(first_dir.path());
    let receiver = journal(second_dir.path());
    let now = moscow(T0);
    let chat = sender.create_chat("A shared journal", None, &now).unwrap();
    let path = first_dir.path().join("synthetic-cover.png");
    std::fs::write(&path, common::attach::png(64, 48)).unwrap();
    let tile = sender.attach_path(&chat.id, &path, &now).unwrap();
    let entry = sender
        .send_entry(
            &chat.id,
            "Synthetic diary #testing",
            None,
            std::slice::from_ref(&tile.id),
            &now,
        )
        .unwrap();
    sender
        .set_message_reaction(&entry.id, "❤️", true, &now)
        .unwrap();
    let mut ops = pending(&sender);
    let mut new_message = ops.pop().unwrap();
    let stamp = new_message.header.groups["core"].clone();
    let raw_future = r#"{"x":1e+30,"z":"a\/b"}"#.to_string();
    new_message.header.groups.insert("future".into(), stamp);
    new_message
        .groups
        .insert("future".into(), raw_future.clone());
    let received_order = [&ops[2], &new_message, &ops[0], &ops[1]];
    let items = received_order
        .iter()
        .enumerate()
        .map(|(i, op)| {
            reported(
                (i + 1) as i64,
                op,
                seal_operation(&account(), &key(1), op).unwrap(),
            )
        })
        .collect();
    let report = receiver.apply_sync_page(page(0, 4, items), &now).unwrap();
    assert_eq!(report.applied, 4);
    assert_eq!(cursor(second_dir.path()).as_deref(), Some("4"));
    let got = &receiver
        .list_messages(&chat.id, None, 10, &now)
        .unwrap()
        .messages[0];
    assert_eq!(got.id, entry.id);
    assert_eq!(got.tags, ["testing"]);
    assert_eq!(got.reactions.len(), 1);
    assert_eq!(got.attachments.len(), 1);
    assert_eq!(
        (got.attachments[0].width, got.attachments[0].height),
        (Some(64), Some(48))
    );
    assert_eq!(
        receiver
            .search("synthetic", &Default::default(), None, 10)
            .unwrap()
            .hits
            .len(),
        1
    );
    let saved: String = raw(second_dir.path())
        .query_row(
            "SELECT groups_raw FROM message WHERE id = ?1 AND server_known = 1",
            [&entry.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        kinige_domain::groups::parse_groups_raw(&saved).unwrap()["future"].get(),
        raw_future
    );
    assert!(receiver.sync_outbox(10).unwrap().is_empty());
}

#[test]
fn a_bad_tag_or_mismatched_authentic_route_rolls_back_every_record_and_the_cursor() {
    let first_dir = tempfile::tempdir().unwrap();
    let sender = journal(first_dir.path());
    let now = moscow(T0);
    sender.send_message(INBOX_ID, "First note", &now).unwrap();
    sender.send_message(INBOX_ID, "Second note", &now).unwrap();
    let ops = pending(&sender);
    for mismatch in [false, true] {
        let second_dir = tempfile::tempdir().unwrap();
        let receiver = journal(second_dir.path());
        let first = reported(
            1,
            &ops[0],
            seal_operation(&account(), &key(1), &ops[0]).unwrap(),
        );
        let second = if mismatch {
            // The header is authentic but the payload would fail strict parsing. Routing takes precedence.
            let bytes = envelope::seal(
                &account(),
                &key(1),
                &ops[1].header.to_bytes().unwrap(),
                b"|",
            )
            .unwrap();
            let mut item = reported(2, &ops[1], bytes);
            item.id = Uuid::new_v4().to_string();
            item
        } else {
            let mut bytes = seal_operation(&account(), &key(1), &ops[1]).unwrap();
            *bytes.last_mut().unwrap() ^= 1;
            reported(2, &ops[1], bytes)
        };
        assert!(
            receiver
                .apply_sync_page(page(0, 2, vec![first, second]), &now)
                .is_err()
        );
        assert_eq!(cursor(second_dir.path()), None);
        assert_eq!(count_rows(second_dir.path(), "message"), 0);
        assert_eq!(count_rows(second_dir.path(), "quarantine"), 0);
    }
}

#[test]
fn unknown_formats_and_keys_are_saved_and_authentic_malformed_payloads_are_quarantined() {
    let first_dir = tempfile::tempdir().unwrap();
    let second_dir = tempfile::tempdir().unwrap();
    let sender = journal(first_dir.path());
    let receiver = journal(second_dir.path());
    let now = moscow(T0);
    sender
        .send_message(INBOX_ID, "Synthetic note", &now)
        .unwrap();
    let op = pending(&sender).pop().unwrap();
    let header = op.header.to_bytes().unwrap();
    let wrong_key = seal_operation(&account(), &key(2), &op).unwrap();
    let malformed = envelope::seal(&account(), &key(1), &header, b"|").unwrap();
    let report = receiver
        .apply_sync_page(
            page(
                0,
                3,
                vec![
                    reported(1, &op, vec![2]),
                    reported(2, &op, wrong_key.clone()),
                    reported(3, &op, malformed.clone()),
                ],
            ),
            &now,
        )
        .unwrap();
    assert_eq!((report.pending_unknown, report.malformed), (2, 1));
    assert_eq!(cursor(second_dir.path()).as_deref(), Some("3"));
    let db = raw(second_dir.path());
    let saved: Vec<Vec<u8>> = db
        .prepare("SELECT envelope FROM pending_unknown ORDER BY seq")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(saved, [vec![2], wrong_key]);
    let saved: Vec<u8> = db
        .query_row(
            "SELECT payload FROM quarantine WHERE reason = 'malformed'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(saved, malformed);
}

#[test]
fn an_envelope_echo_with_the_original_ciphertext_acknowledges_a_lost_push_response() {
    let dir = tempfile::tempdir().unwrap();
    let store = journal(dir.path());
    let now = moscow(T0);
    store
        .send_message(INBOX_ID, "Confirm this note", &now)
        .unwrap();
    let output = store.sync_outbox(4).unwrap().pop().unwrap();
    let op = open_operation(&output.envelope, &account(), &key(1)).unwrap();
    let echo = reported(1, &op, output.envelope);
    store.apply_sync_page(page(0, 1, vec![echo]), &now).unwrap();
    assert_eq!(cursor(dir.path()).as_deref(), Some("1"));
    assert_eq!(count_rows(dir.path(), "change_outbox"), 0);
    assert_eq!(count_rows(dir.path(), "message"), 1);
}

#[test]
fn edits_and_date_changes_write_the_received_devices_lineage_into_their_envelopes() {
    let first_dir = tempfile::tempdir().unwrap();
    let second_dir = tempfile::tempdir().unwrap();
    let first = journal(first_dir.path());
    let second = journal(second_dir.path());
    let now = moscow(T0);
    let entry = first.send_message(INBOX_ID, "Initial", &now).unwrap();
    let bytes = first.sync_outbox(4).unwrap().pop().unwrap().envelope;
    let initial = open_operation(&bytes, &account(), &key(1)).unwrap();
    second
        .apply_sync_page(page(0, 1, vec![reported(1, &initial, bytes)]), &now)
        .unwrap();
    second
        .edit_message(&entry.id, "Changed", &moscow(T0 + MINUTE))
        .unwrap();
    second
        .set_message_date(&entry.id, "2026-10-06", &moscow(T0 + 2 * MINUTE))
        .unwrap();
    let final_op = pending(&second).pop().unwrap();
    assert_eq!(final_op.header.id, entry.id);
    for name in ["body", "placement"] {
        let group: serde_json::Value = serde_json::from_str(&final_op.groups[name]).unwrap();
        assert_eq!(
            group["vv"],
            serde_json::json!([
                initial.header.groups[name].h,
                final_op.header.groups[name].h
            ])
        );
    }
}

#[test]
fn two_independent_text_edits_keep_the_same_conflict_revision_on_both_stores() {
    let first_dir = tempfile::tempdir().unwrap();
    let second_dir = tempfile::tempdir().unwrap();
    let first = journal(first_dir.path());
    let second = journal(second_dir.path());
    let now = moscow(T0);
    let entry = first
        .send_message(INBOX_ID, "Original shared note", &now)
        .unwrap();
    let initial = first.sync_outbox(4).unwrap().pop().unwrap().envelope;
    let op = open_operation(&initial, &account(), &key(1)).unwrap();
    first
        .apply_sync_page(page(0, 1, vec![reported(1, &op, initial.clone())]), &now)
        .unwrap();
    second
        .apply_sync_page(page(0, 1, vec![reported(1, &op, initial)]), &now)
        .unwrap();

    let later = moscow(T0 + MINUTE);
    first
        .edit_message(&entry.id, "Offline edit on first device", &later)
        .unwrap();
    second
        .edit_message(&entry.id, "Offline edit on second device", &later)
        .unwrap();
    let one = first.sync_outbox(4).unwrap().remove(0).envelope;
    let two = second.sync_outbox(4).unwrap().remove(0).envelope;
    let first_edit = open_operation(&one, &account(), &key(1)).unwrap();
    let second_edit = open_operation(&two, &account(), &key(1)).unwrap();
    first
        .apply_sync_page(page(1, 2, vec![reported(2, &second_edit, two)]), &later)
        .unwrap();
    second
        .apply_sync_page(page(1, 2, vec![reported(2, &first_edit, one)]), &later)
        .unwrap();

    let read = |dir: &Path| {
        let db = raw(dir);
        let winner: String = db
            .query_row("SELECT body_md FROM message", [], |row| row.get(0))
            .unwrap();
        let revisions: Vec<(String, String)> = db
            .prepare("SELECT id, snapshot_json FROM message_revision WHERE reason = 'conflict'")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        (winner, revisions)
    };
    let (winner, revisions) = read(first_dir.path());
    assert_eq!(read(second_dir.path()), (winner.clone(), revisions.clone()));
    assert_eq!(revisions.len(), 1);
    let loser = if winner.contains("first device") {
        "second device"
    } else {
        "first device"
    };
    assert!(revisions[0].1.contains(loser));
    for store in [&first, &second] {
        let visible = store.list_messages(INBOX_ID, None, 10, &later).unwrap();
        assert_eq!(visible.messages[0].has_conflict, Some(true));
        let alternatives = store.list_sync_conflicts(&entry.id, None).unwrap();
        assert!(alternatives.next.is_none());
        assert!(
            matches!(&alternatives.versions[..], [kinige_domain::sync_ui::ConflictVersion::Text { markdown, .. }] if markdown.contains(loser))
        );
    }
}

#[path = "sync_receive/reactions.rs"]
mod reactions;
