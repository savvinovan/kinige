//! Slice 14 store tests: atomic batch delete/restore/move, version history listing & reversible restore,
//! jump-to-date fallback rules, and weighted random entry lookup.

#![cfg(test)]

mod common;

use common::*;
use kinige_domain::groups::INBOX_ID;
use kinige_store::{Now, PageAt, StoreError};

fn at(ms: i64) -> Now {
    Now::at(ms, "UTC")
}

#[test]
fn batch_delete_and_restore_are_atomic_and_deduplicate_ids() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let m1 = store
        .send_message(INBOX_ID, "first", &at(1_700_000_000_000))
        .unwrap();
    let m2 = store
        .send_message(INBOX_ID, "second", &at(1_700_000_001_000))
        .unwrap();
    let m3 = store
        .send_message(INBOX_ID, "third", &at(1_700_000_002_000))
        .unwrap();

    // Duplicate IDs + unknown ID: deletes exactly m1 and m2 once.
    let ids = vec![
        m1.id.clone(),
        m2.id.clone(),
        m1.id.clone(),
        "missing-id".into(),
    ];
    let deleted = store.delete_messages(&ids, &at(1_700_000_005_000)).unwrap();
    assert_eq!(deleted, 2);

    let live = store
        .list_messages_page(INBOX_ID, PageAt::Latest, 20, None, &at(1_700_000_006_000))
        .unwrap();
    assert_eq!(live.messages.len(), 1);
    assert_eq!(live.messages[0].id, m3.id);

    // Deleting the same ids again is a no-op.
    assert_eq!(
        store.delete_messages(&ids, &at(1_700_000_007_000)).unwrap(),
        0
    );

    // Restoring brings both back in one transaction.
    let restored = store
        .restore_messages(&ids, &at(1_700_000_008_000))
        .unwrap();
    assert_eq!(restored, 2);
    let live_after = store
        .list_messages_page(INBOX_ID, PageAt::Latest, 20, None, &at(1_700_000_009_000))
        .unwrap();
    assert_eq!(live_after.messages.len(), 3);
}

#[test]
fn batch_move_moves_entries_atomically_and_rejects_bad_chat_or_trashed_entry() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let work = store
        .create_chat("Work", None, &at(1_700_000_000_000))
        .unwrap();
    let m1 = store
        .send_message(INBOX_ID, "alpha", &at(1_700_000_001_000))
        .unwrap();
    let m2 = store
        .send_message(INBOX_ID, "beta", &at(1_700_000_002_000))
        .unwrap();
    let trashed = store
        .send_message(INBOX_ID, "gone", &at(1_700_000_003_000))
        .unwrap();
    store
        .delete_message(&trashed.id, &at(1_700_000_004_000))
        .unwrap();

    // Non-existent target chat is rejected.
    let err = store
        .move_messages(
            &[m1.id.clone()],
            "00000000-0000-4000-8000-000000000099",
            &at(1_700_000_005_000),
        )
        .unwrap_err();
    assert!(matches!(err, StoreError::ChatNotFound));

    // A batch containing a trashed entry rolls back the whole batch atomically.
    let err = store
        .move_messages(
            &[m1.id.clone(), trashed.id.clone()],
            &work.id,
            &at(1_700_000_006_000),
        )
        .unwrap_err();
    assert!(matches!(err, StoreError::MessageInTrash));
    assert_eq!(
        store
            .list_messages_page(&work.id, PageAt::Latest, 20, None, &at(1_700_000_007_000))
            .unwrap()
            .messages
            .len(),
        0
    );

    // Valid batch moves both entries cleanly.
    let moved = store
        .move_messages(
            &[m1.id.clone(), m2.id.clone()],
            &work.id,
            &at(1_700_000_008_000),
        )
        .unwrap();
    assert_eq!(moved, 2);
    let in_work = store
        .list_messages_page(&work.id, PageAt::Latest, 20, None, &at(1_700_000_009_000))
        .unwrap();
    assert_eq!(in_work.messages.len(), 2);

    // Over-limit batch is rejected cleanly.
    let too_many: Vec<String> = (0..501).map(|i| format!("id-{i}")).collect();
    assert!(
        store
            .delete_messages(&too_many, &at(1_700_000_010_000))
            .is_err()
    );
}

#[test]
fn version_history_lists_edits_newest_first_and_sets_has_revisions() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let created = store
        .send_message(INBOX_ID, "v1", &at(1_700_000_000_000))
        .unwrap();
    assert_eq!(created.has_revisions, None);
    assert!(
        store
            .list_message_revisions(&created.id)
            .unwrap()
            .is_empty()
    );

    let v2 = store
        .edit_message(&created.id, "v2", &at(1_700_000_010_000))
        .unwrap();
    assert_eq!(v2.has_revisions, Some(true));

    let v3 = store
        .edit_message(&created.id, "v3", &at(1_700_000_020_000))
        .unwrap();
    assert_eq!(v3.has_revisions, Some(true));

    let revisions = store.list_message_revisions(&created.id).unwrap();
    assert_eq!(revisions.len(), 2);
    assert_eq!(revisions[0].body_md, "v2");
    assert_eq!(revisions[0].reason, "edit");
    assert_eq!(revisions[1].body_md, "v1");

    // Restoring v1 via edit_message preserves v3 as a new revision so restore is reversible.
    store
        .edit_message(&created.id, &revisions[1].body_md, &at(1_700_000_030_000))
        .unwrap();
    let after = store.list_message_revisions(&created.id).unwrap();
    assert_eq!(after.len(), 3);
    assert_eq!(after[0].body_md, "v3");

    assert!(matches!(
        store.list_message_revisions("missing"),
        Err(StoreError::MessageNotFound)
    ));
}

#[test]
fn date_jump_target_and_random_entry_resolve_expected_live_entries() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    // Empty journal -> None.
    assert_eq!(
        store.date_jump_target(INBOX_ID, "2026-10-20").unwrap(),
        None
    );
    assert_eq!(store.random_entry(None).unwrap(), None);

    let m_oct10 = store
        .send_message(INBOX_ID, "oct 10", &at(1_700_000_000_000))
        .unwrap();
    store
        .set_message_date(&m_oct10.id, "2026-10-10", &at(1_700_000_001_000))
        .unwrap();
    let m_oct20 = store
        .send_message(INBOX_ID, "oct 20", &at(1_700_000_002_000))
        .unwrap();
    store
        .set_message_date(&m_oct20.id, "2026-10-20", &at(1_700_000_003_000))
        .unwrap();

    // Exact match.
    assert_eq!(
        store
            .date_jump_target(INBOX_ID, "2026-10-20")
            .unwrap()
            .unwrap()
            .message_id,
        m_oct20.id
    );
    // Gap between days -> nearest earlier day.
    assert_eq!(
        store
            .date_jump_target(INBOX_ID, "2026-10-15")
            .unwrap()
            .unwrap()
            .message_id,
        m_oct10.id
    );
    // Before oldest day -> nearest later day.
    assert_eq!(
        store
            .date_jump_target(INBOX_ID, "2026-10-01")
            .unwrap()
            .unwrap()
            .message_id,
        m_oct10.id
    );
    // Invalid date or unknown chat -> explicit errors.
    assert!(matches!(
        store.date_jump_target(INBOX_ID, "2026-99-99"),
        Err(StoreError::InvalidDate)
    ));
    assert!(matches!(
        store.date_jump_target("not-a-uuid", "2026-10-10"),
        Err(StoreError::ChatNotFound)
    ));

    // Random entry returns one of the live entries.
    let picked = store.random_entry(Some(INBOX_ID)).unwrap().unwrap();
    assert_eq!(picked.chat_id, INBOX_ID);
    assert!(picked.message_id == m_oct10.id || picked.message_id == m_oct20.id);
}
