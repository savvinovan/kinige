//! Store integration tests for slice 15: pinned entries, cross-chat smart views, and forest undergrowth.

#![cfg(test)]

mod common;

use common::open;
use kinige_domain::groups::INBOX_ID;
use kinige_domain::{FirstWeekday, MessageFlag, SmartViewKind};
use kinige_store::{Now, StoreError};

fn at(ms: i64) -> Now {
    Now::at(ms, "UTC")
}

#[test]
fn pinning_sets_pinned_at_lists_newest_first_and_rejects_trashed() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let work = store
        .create_chat("Work", None, &at(1_700_000_000_000))
        .unwrap();

    let m1 = store
        .send_message(INBOX_ID, "First pin", &at(1_700_000_001_000))
        .unwrap();
    let m2 = store
        .send_message(INBOX_ID, "Second pin", &at(1_700_000_002_000))
        .unwrap();
    let m3 = store
        .send_message(&work.id, "Other chat pin", &at(1_700_000_003_000))
        .unwrap();

    let p1 = store
        .set_message_flag(&m1.id, MessageFlag::Pinned, true, &at(1_700_000_010_000))
        .unwrap();
    assert_eq!(p1.pinned_at, Some(1_700_000_010_000));
    let p2 = store
        .set_message_flag(&m2.id, MessageFlag::Pinned, true, &at(1_700_000_020_000))
        .unwrap();
    assert_eq!(p2.pinned_at, Some(1_700_000_020_000));
    store
        .set_message_flag(&m3.id, MessageFlag::Pinned, true, &at(1_700_000_030_000))
        .unwrap();

    let pinned = store.list_pinned_messages(INBOX_ID).unwrap();
    let ids: Vec<&str> = pinned.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec![m2.id.as_str(), m1.id.as_str()]);

    // Unpin removes it from the list.
    let unpinned = store
        .set_message_flag(&m2.id, MessageFlag::Pinned, false, &at(1_700_000_040_000))
        .unwrap();
    assert_eq!(unpinned.pinned_at, None);
    let pinned_after = store.list_pinned_messages(INBOX_ID).unwrap();
    assert_eq!(pinned_after.len(), 1);
    assert_eq!(pinned_after[0].id, m1.id);

    // Deleting a pinned entry hides it from pinned list, and pinning a trashed entry is rejected.
    store
        .delete_message(&m1.id, &at(1_700_000_050_000))
        .unwrap();
    assert!(store.list_pinned_messages(INBOX_ID).unwrap().is_empty());
    let err = store
        .set_message_flag(&m1.id, MessageFlag::Pinned, true, &at(1_700_000_060_000))
        .unwrap_err();
    assert!(matches!(err, StoreError::MessageInTrash));

    // Unknown chat returns ChatNotFound.
    let err = store
        .list_pinned_messages("00000000-0000-4000-8000-000000009999")
        .unwrap_err();
    assert!(matches!(err, StoreError::ChatNotFound));
}

#[test]
fn smart_views_return_cross_chat_favorites_tasks_and_live_counts() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let ideas = store
        .create_chat("Ideas", Some("💡"), &at(1_700_000_000_000))
        .unwrap();

    let fav = store
        .send_message(INBOX_ID, "Beloved note", &at(1_700_000_001_000))
        .unwrap();
    let open_task = store
        .send_message(&ideas.id, "Ship v0.15", &at(1_700_000_002_000))
        .unwrap();
    let done_task = store
        .send_message(INBOX_ID, "Already shipped", &at(1_700_000_003_000))
        .unwrap();
    let deleted_task = store
        .send_message(INBOX_ID, "Trashed task", &at(1_700_000_004_000))
        .unwrap();

    store
        .set_message_flag(&fav.id, MessageFlag::Favorite, true, &at(1_700_000_010_000))
        .unwrap();
    for id in [&open_task.id, &done_task.id, &deleted_task.id] {
        store
            .set_message_flag(id, MessageFlag::Task, true, &at(1_700_000_011_000))
            .unwrap();
    }
    store
        .set_message_flag(
            &done_task.id,
            MessageFlag::TaskDone,
            true,
            &at(1_700_000_012_000),
        )
        .unwrap();
    store
        .delete_message(&deleted_task.id, &at(1_700_000_013_000))
        .unwrap();

    let favs = store
        .list_smart_entries(SmartViewKind::Favorites, 50)
        .unwrap();
    assert_eq!(favs.favorites_count, 1);
    assert_eq!(favs.open_tasks_count, 1);
    assert_eq!(favs.items.len(), 1);
    assert_eq!(favs.items[0].message.id, fav.id);
    assert!(favs.items[0].chat_is_inbox);

    let open = store
        .list_smart_entries(SmartViewKind::TasksOpen, 50)
        .unwrap();
    assert_eq!(open.items.len(), 1);
    assert_eq!(open.items[0].message.id, open_task.id);
    assert_eq!(open.items[0].chat_title, "Ideas");
    assert_eq!(open.items[0].chat_icon.as_deref(), Some("💡"));

    let done = store
        .list_smart_entries(SmartViewKind::TasksDone, 50)
        .unwrap();
    assert_eq!(done.items.len(), 1);
    assert_eq!(done.items[0].message.id, done_task.id);

    let all = store
        .list_smart_entries(SmartViewKind::TasksAll, 1)
        .unwrap();
    assert_eq!(all.items.len(), 1);
    assert!(all.has_more);
    // Open tasks come before done tasks in TasksAll.
    assert_eq!(all.items[0].message.id, open_task.id);
}

#[test]
fn forest_undergrowth_grows_from_favorites_cross_day_replies_and_rereads() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    // 2026-06-10 12:00 UTC -> journal_date 2026-06-10
    let day1 = at(1_781_092_800_000);
    // 2026-06-15 12:00 UTC -> journal_date 2026-06-15
    let day2 = at(1_781_524_800_000);

    let m1 = store
        .send_message(INBOX_ID, "Quiet summer reflection", &day1)
        .unwrap();
    let y0 = store
        .get_forest_year(2026, FirstWeekday::Monday, &day2)
        .unwrap();
    let d0 = y0.days.iter().find(|d| d.date == m1.journal_date).unwrap();
    assert_eq!(d0.undergrowth, None);

    // Signal 1: favorite -> undergrowth 1.
    store
        .set_message_flag(&m1.id, MessageFlag::Favorite, true, &day2)
        .unwrap();
    let y1 = store
        .get_forest_year(2026, FirstWeekday::Monday, &day2)
        .unwrap();
    let d1 = y1.days.iter().find(|d| d.date == m1.journal_date).unwrap();
    assert_eq!(d1.undergrowth, Some(1));

    // Signal 2: reply written on another day -> undergrowth 2.
    store
        .send_reply(INBOX_ID, "Looking back on this", Some(&m1.id), &day2)
        .unwrap();
    let y2 = store
        .get_forest_year(2026, FirstWeekday::Monday, &day2)
        .unwrap();
    let d2 = y2.days.iter().find(|d| d.date == m1.journal_date).unwrap();
    assert_eq!(d2.undergrowth, Some(2));

    // Signal 3: recorded reread -> undergrowth 3.
    store.record_forest_reread(&m1.journal_date).unwrap();
    let y3 = store
        .get_forest_year(2026, FirstWeekday::Monday, &day2)
        .unwrap();
    let d3 = y3.days.iter().find(|d| d.date == m1.journal_date).unwrap();
    assert_eq!(d3.undergrowth, Some(3));

    // Invalid date rejected.
    assert!(matches!(
        store.record_forest_reread("2026-02-30"),
        Err(StoreError::InvalidDate)
    ));
}

#[test]
fn pinning_respects_read_only_canonical_flags_group_and_idempotency() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let m1 = store
        .send_message(INBOX_ID, "Canonical pin check", &at(1_700_000_001_000))
        .unwrap();

    let pinned = store
        .set_message_flag(&m1.id, MessageFlag::Pinned, true, &at(1_700_000_010_000))
        .unwrap();
    assert_eq!(pinned.pinned_at, Some(1_700_000_010_000));

    let conn = rusqlite::Connection::open(dir.path().join("kinige.db")).unwrap();
    let (hlc_first, groups_first): (String, String) = conn
        .query_row(
            "SELECT hlc_json, groups_raw FROM message WHERE id = ?1",
            [&m1.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&groups_first).unwrap();
    assert_eq!(
        parsed["flags"],
        serde_json::json!({
            "favorite_at": null,
            "is_task": false,
            "pinned_at": 1_700_000_010_000_i64,
            "task_done_at": null
        })
    );
    let hlc_obj: serde_json::Value = serde_json::from_str(&hlc_first).unwrap();
    assert_eq!(hlc_obj["flags"]["sv"], 1);

    // Idempotent second pin: HLC and groups_raw stay byte-identical.
    let again = store
        .set_message_flag(&m1.id, MessageFlag::Pinned, true, &at(1_700_000_020_000))
        .unwrap();
    assert_eq!(again.pinned_at, Some(1_700_000_010_000));
    let (hlc_second, groups_second): (String, String) = conn
        .query_row(
            "SELECT hlc_json, groups_raw FROM message WHERE id = ?1",
            [&m1.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(hlc_first, hlc_second);
    assert_eq!(groups_first, groups_second);

    // Unsupported schema_version (ReadOnly) rejects pinning/unpinning without mutating.
    let mut future_hlc = hlc_obj;
    future_hlc["flags"]["sv"] = serde_json::json!(99);
    conn.execute(
        "UPDATE message SET hlc_json = ?1, schema_version = 99 WHERE id = ?2",
        rusqlite::params![future_hlc.to_string(), &m1.id],
    )
    .unwrap();
    let err = store
        .set_message_flag(&m1.id, MessageFlag::Pinned, false, &at(1_700_000_030_000))
        .unwrap_err();
    assert!(matches!(err, StoreError::ReadOnly));
}

#[test]
fn forest_reread_recovers_from_corrupt_setting_and_evicts_oldest_over_cap() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let conn = rusqlite::Connection::open(dir.path().join("kinige.db")).unwrap();

    // Corrupt app_setting JSON is safely ignored and overwritten cleanly.
    conn.execute(
        "INSERT OR REPLACE INTO app_setting(key, value) VALUES ('forest_reread_days', 'not-valid-json{')",
        [],
    )
    .unwrap();
    store.record_forest_reread("2026-06-10").unwrap();
    let raw: String = conn
        .query_row(
            "SELECT value FROM app_setting WHERE key = 'forest_reread_days'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let saved: Vec<String> = serde_json::from_str(&raw).unwrap();
    assert_eq!(saved, vec!["2026-06-10"]);

    // Seed MAX_FOREST_REREAD_DAYS valid dates and verify adding a newer date evicts the oldest.
    let mut seeded = Vec::with_capacity(kinige_domain::MAX_FOREST_REREAD_DAYS);
    let mut cursor = jiff::civil::Date::new(2015, 1, 1).unwrap();
    for _ in 0..kinige_domain::MAX_FOREST_REREAD_DAYS {
        seeded.push(cursor.to_string());
        cursor = cursor.tomorrow().unwrap();
    }
    let oldest_before = seeded[0].clone();
    conn.execute(
        "INSERT OR REPLACE INTO app_setting(key, value) VALUES ('forest_reread_days', ?1)",
        [serde_json::to_string(&seeded).unwrap()],
    )
    .unwrap();
    store.record_forest_reread("2026-06-11").unwrap();
    let raw_after: String = conn
        .query_row(
            "SELECT value FROM app_setting WHERE key = 'forest_reread_days'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let after: Vec<String> = serde_json::from_str(&raw_after).unwrap();
    assert_eq!(after.len(), kinige_domain::MAX_FOREST_REREAD_DAYS);
    assert!(!after.contains(&oldest_before));
    assert!(after.contains(&"2026-06-11".to_string()));
}
