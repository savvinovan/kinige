//! Regression tests for review hardening in `kinige-store` and `kinige-domain`.

#![cfg(test)]

mod common;

use common::agent::*;
use common::attach::*;
use common::days::at;
use common::*;
use kinige_domain::AgentMode;
use kinige_domain::groups::INBOX_ID;
use kinige_domain::hlc::{Clock, HlcError};
use kinige_store::{AgentError, MediaVariant, Now, Store, StoreError, StoreOptions};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn now() -> Now {
    at(2026, 11, 3, 12, 0)
}

fn wait_until(mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if check() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(check(), "timed out waiting for background mirror pass");
}

#[test]
fn hlc_tick_does_not_overflow_on_max_counter_or_wall() {
    let max_counter = Clock {
        l: 1_000,
        c: u32::MAX,
    };
    assert_eq!(max_counter.tick(1_000).unwrap(), Clock { l: 1_001, c: 0 });
    let max_wall = Clock {
        l: u64::MAX,
        c: u32::MAX,
    };
    assert_eq!(max_wall.tick(0), Err(HlcError::WallOverflow));
}

#[test]
fn mirror_keeps_foreign_colliding_file_and_does_not_delete_it_later() {
    let dir = tempfile::tempdir().unwrap();
    let mirror = dir.path().join("mirror");
    let day_dir = mirror.join("Inbox").join("2026").join("2026-11-03");
    std::fs::create_dir_all(&day_dir).unwrap();
    let foreign = day_dir.join("notes.pdf");
    std::fs::write(&foreign, b"user original document").unwrap();

    let mut opts = StoreOptions::new(dir.path().join("kinige.db"), Some(mirror.clone()));
    opts.start_maintenance = false;
    opts.mirror_retry = Duration::from_millis(20);
    let store = Store::open_at(opts, &now()).unwrap();

    let src_dir = dir.path().join("src");
    std::fs::create_dir_all(&src_dir).unwrap();
    let src = write(&src_dir, "notes.pdf", b"%PDF-1.7 test");
    let tile = store.attach_path(INBOX_ID, &src, &now()).unwrap();
    let entry = store
        .send_entry(INBOX_ID, "with pdf", None, &[tile.id], &now())
        .unwrap();

    let day_md = mirror.join("Inbox").join("2026").join("2026-11-03.md");
    wait_until(|| day_md.exists());
    // The foreign file must still hold its original bytes.
    assert_eq!(std::fs::read(&foreign).unwrap(), b"user original document");

    // Delete the entry so Kinige no longer wants `notes.pdf` in the day folder.
    store.delete_message(&entry.id, &now()).unwrap();
    wait_until(|| !day_md.exists());
    // The foreign file must STILL exist untouched because Kinige never owned it.
    assert_eq!(
        std::fs::read(&foreign).unwrap(),
        b"user original document",
        "Kinige must not delete a colliding foreign file it kept via Existing::Keep"
    );
}

#[test]
fn switching_mirror_folder_clears_ownership_so_foreign_files_in_new_folder_survive() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("mirror-1");
    let second = dir.path().join("mirror-2");
    let mut opts = StoreOptions::new(dir.path().join("kinige.db"), Some(first.clone()));
    opts.start_maintenance = false;
    opts.mirror_retry = Duration::from_millis(20);
    let store = Store::open_at(opts, &now()).unwrap();

    let src_dir = dir.path().join("src");
    std::fs::create_dir_all(&src_dir).unwrap();
    let src = write(&src_dir, "report.pdf", b"%PDF-1.7 first");
    let tile = store.attach_path(INBOX_ID, &src, &now()).unwrap();
    let entry = store
        .send_entry(INBOX_ID, "report", None, &[tile.id], &now())
        .unwrap();
    wait_until(|| first.join("Inbox/2026/2026-11-03/report.pdf").exists());

    // Pre-populate a user file with the same name in the second mirror folder.
    let second_day = second.join("Inbox/2026/2026-11-03");
    std::fs::create_dir_all(&second_day).unwrap();
    let user_file = second_day.join("report.pdf");
    std::fs::write(&user_file, b"precious user file").unwrap();

    store.set_mirror_dir(&second).unwrap();
    wait_until(|| second.join("Inbox/2026/2026-11-03.md").exists());
    assert_eq!(std::fs::read(&user_file).unwrap(), b"precious user file");

    store.delete_message(&entry.id, &now()).unwrap();
    wait_until(|| !second.join("Inbox/2026/2026-11-03.md").exists());
    assert_eq!(std::fs::read(&user_file).unwrap(), b"precious user file");
}

#[test]
fn agent_read_rechecks_enabled_inside_writer_transaction() {
    let a = agent(AgentMode::Read, true);
    a.store
        .send_message(INBOX_ID, "private journal entry", &moscow(T0))
        .unwrap();
    let killer = a.store.clone();
    a.store.set_agent_gap_hook_for_test(Some(Arc::new(move || {
        killer.set_agent_enabled(false).unwrap();
    })));
    let err = call(&a.store, "list_chats", json!({}), T0).unwrap_err();
    assert_eq!(err, AgentError::Disabled);
    a.store.set_agent_gap_hook_for_test(None);
}

#[test]
fn soft_deleted_attachments_are_not_served_by_media_or_prepare_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = StoreOptions::new(dir.path().join("kinige.db"), None);
    opts.start_mirror = false;
    opts.start_maintenance = false;
    let store = Store::open_at(opts, &now()).unwrap();
    let src_dir = dir.path().join("src");
    std::fs::create_dir_all(&src_dir).unwrap();
    let img = write(&src_dir, "pic.png", &png(4, 4));
    let tile = store.attach_path(INBOX_ID, &img, &now()).unwrap();
    let _entry = store
        .send_entry(
            INBOX_ID,
            "pic",
            None,
            std::slice::from_ref(&tile.id),
            &now(),
        )
        .unwrap();
    assert!(store.media(&tile.id, MediaVariant::Full).is_some());
    assert!(store.prepare_open(&tile.id).is_ok());

    raw(dir.path())
        .execute(
            "UPDATE attachment SET deleted_at = 1 WHERE id = ?1",
            [&tile.id],
        )
        .unwrap();
    assert!(store.media(&tile.id, MediaVariant::Full).is_none());
    assert!(matches!(
        store.prepare_open(&tile.id),
        Err(StoreError::AttachmentNotFound)
    ));
}
