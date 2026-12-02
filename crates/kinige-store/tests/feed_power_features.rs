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
            std::slice::from_ref(&m1.id),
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

    // Random entry returns one of the live entries and rejects unknown chat UUIDs.
    let picked = store.random_entry(Some(INBOX_ID)).unwrap().unwrap();
    assert_eq!(picked.chat_id, INBOX_ID);
    assert!(picked.message_id == m_oct10.id || picked.message_id == m_oct20.id);
    assert!(matches!(
        store.random_entry(Some("00000000-0000-4000-8000-000000000099")),
        Err(StoreError::ChatNotFound)
    ));
}

#[test]
fn batch_ops_mark_mirror_dirty_roll_back_on_read_only_and_cancel_purge_on_restore() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let work = store
        .create_chat("Work", None, &at(1_700_000_000_000))
        .unwrap();
    let m1 = store
        .send_message(INBOX_ID, "writable", &at(1_700_000_001_000))
        .unwrap();
    let m2 = store
        .send_message(INBOX_ID, "future-sv", &at(1_700_000_002_000))
        .unwrap();

    // Mark m2 as having an unsupported future schema version so it is read-only.
    let conn = raw(dir.path());
    let future_hlc =
        r#"{"body":{"h":"0000000000001-00000-5f0c3e2a-9b1d-4c7e-8a64-0d2f1b3c4e5f","sv":99}}"#;
    conn.execute(
        "UPDATE message SET hlc_json = ?1, schema_version = 99 WHERE id = ?2",
        (future_hlc, &m2.id),
    )
    .unwrap();

    // Batch delete containing a read-only entry rolls back m1 too.
    let err = store
        .delete_messages(&[m1.id.clone(), m2.id.clone()], &at(1_700_000_003_000))
        .unwrap_err();
    assert!(matches!(err, StoreError::ReadOnly));
    assert_eq!(
        store
            .list_messages_page(INBOX_ID, PageAt::Latest, 20, None, &at(1_700_000_004_000))
            .unwrap()
            .messages
            .len(),
        2
    );

    // Batch move marks both old and new (chat_id, journal_date) dirty and sets placement_base for server-known entries.
    conn.execute("DELETE FROM mirror_dirty", []).unwrap();
    conn.execute(
        "UPDATE message SET server_known = 1 WHERE id = ?1",
        [&m1.id],
    )
    .unwrap();
    assert_eq!(
        store
            .move_messages(
                std::slice::from_ref(&m1.id),
                &work.id,
                &at(1_700_000_005_000)
            )
            .unwrap(),
        1
    );
    let dirty_chats: Vec<String> = {
        let mut s = conn
            .prepare("SELECT chat_id FROM mirror_dirty ORDER BY chat_id")
            .unwrap();
        s.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert!(dirty_chats.contains(&INBOX_ID.to_string()));
    assert!(dirty_chats.contains(&work.id));
    let placement_base: Option<String> = conn
        .query_row(
            "SELECT placement_base FROM message WHERE id = ?1",
            [&m1.id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(placement_base.is_some());

    // Batch delete + pending sync_purge_request -> restore_messages cancels the purge request.
    assert_eq!(
        store
            .delete_messages(std::slice::from_ref(&m1.id), &at(1_700_000_006_000))
            .unwrap(),
        1
    );
    conn.execute(
        "INSERT OR IGNORE INTO sync_purge_request(entity, entity_id) VALUES ('message', ?1)",
        [&m1.id],
    )
    .unwrap();
    assert_eq!(
        store
            .restore_messages(std::slice::from_ref(&m1.id), &at(1_700_000_007_000))
            .unwrap(),
        1
    );
    let remaining_purge: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sync_purge_request WHERE entity_id = ?1",
            [&m1.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(remaining_purge, 0);
}

#[test]
fn revisions_include_conflicts_and_exclude_future_schema_versions_from_has_revisions() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let m = store
        .send_message(INBOX_ID, "base", &at(1_700_000_000_000))
        .unwrap();
    let conn = raw(dir.path());

    // Insert only a future-schema revision -> has_revisions stays None and list_message_revisions returns empty.
    conn.execute(
        "INSERT INTO message_revision(id, message_id, snapshot_json, saved_at, reason, hlc_json, server_known, schema_version, groups_raw) \
         VALUES ('rev-future', ?1, '{\"g\":\"body\",\"sv\":99,\"raw\":\"{\\\"body_md\\\":\\\"future\\\"}\"}', 100, 'conflict', '{}', 0, 99, '{}')",
        [&m.id],
    )
    .unwrap();
    let page = store
        .list_messages_page(INBOX_ID, PageAt::Latest, 20, None, &at(1_700_000_001_000))
        .unwrap();
    assert_eq!(page.messages[0].has_revisions, None);
    assert!(store.list_message_revisions(&m.id).unwrap().is_empty());

    // Insert a supported conflict revision -> has_revisions becomes Some(true) and it is returned.
    conn.execute(
        "INSERT INTO message_revision(id, message_id, snapshot_json, saved_at, reason, hlc_json, server_known, schema_version, groups_raw) \
         VALUES ('rev-conflict', ?1, '{\"g\":\"body\",\"sv\":1,\"raw\":\"{\\\"body_md\\\":\\\"conflict text\\\"}\"}', 200, 'conflict', '{}', 0, 1, '{}')",
        [&m.id],
    )
    .unwrap();
    let page = store
        .list_messages_page(INBOX_ID, PageAt::Latest, 20, None, &at(1_700_000_002_000))
        .unwrap();
    assert_eq!(page.messages[0].has_revisions, Some(true));
    let revs = store.list_message_revisions(&m.id).unwrap();
    assert_eq!(revs.len(), 1);
    assert_eq!(revs[0].reason, "conflict");
    assert_eq!(revs[0].body_md, "conflict text");
}
