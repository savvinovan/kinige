//! Integration tests for Slice 16: full export/import (PRD §16), shared media panel,
//! tag explorer & bulk rename/merge, and opt-in link previews setting.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use kinige_domain::groups::INBOX_ID;
use kinige_domain::{ExportImportMode, MessageFlag, SharedMediaKind};
use kinige_store::{Now, Store, StoreError, StoreOptions};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn open_store(dir: &Path) -> Store {
    let mut opts = StoreOptions::new(dir.join("kinige.db"), None);
    opts.start_mirror = false;
    opts.start_maintenance = false;
    Store::open(opts).expect("open store")
}

fn now(ms: i64) -> Now {
    Now {
        ms,
        tz: "UTC".into(),
        utc_offset_secs: 0,
    }
}

#[test]
fn export_inspect_verify_tamper_restore_merge_and_copy() {
    let src_dir = TempDir::new().unwrap();
    let store = open_store(src_dir.path());

    let work = store
        .create_chat("Работа", Some("💼"), &now(1_700_000_000_000))
        .unwrap();
    let m1 = store
        .send_entry(
            INBOX_ID,
            "Первая запись #идея https://example.com/a",
            None,
            &[],
            &now(1_700_000_010_000),
        )
        .unwrap();
    let m2 = store
        .send_entry(
            &work.id,
            "Ответная заметка #работа",
            None,
            &[],
            &now(1_700_000_020_000),
        )
        .unwrap();
    store
        .set_message_flag(&m2.id, MessageFlag::Task, true, &now(1_700_000_025_000))
        .unwrap();
    store
        .set_message_flag(&m2.id, MessageFlag::Pinned, true, &now(1_700_000_026_000))
        .unwrap();
    store
        .edit_message(
            &m1.id,
            "Отредактированная запись #идея",
            &now(1_700_000_030_000),
        )
        .unwrap();

    // Trashed entry: must appear in data/messages.jsonl, must NOT appear in readable Markdown (PRD §16)
    let trashed = store
        .send_entry(
            INBOX_ID,
            "Секрет в корзине",
            None,
            &[],
            &now(1_700_000_040_000),
        )
        .unwrap();
    store
        .delete_message(&trashed.id, &now(1_700_000_045_000))
        .unwrap();

    let out_parent = TempDir::new().unwrap();
    let report = store
        .export_journal(out_parent.path(), &now(1_700_000_050_000))
        .unwrap();
    assert_eq!(report.chats, 2);
    assert_eq!(report.messages, 2);
    assert_eq!(report.trash_messages, 1);
    assert_eq!(report.revisions, 1);

    let export_path = Path::new(&report.output_dir);
    assert!(export_path.join("manifest.json").is_file());
    assert!(export_path.join("data/messages.jsonl").is_file());
    let md_dir = export_path.join("chats/inbox");
    let md_files: Vec<_> = fs::read_dir(&md_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(md_files.len(), 1);
    let md_text = fs::read_to_string(&md_files[0]).unwrap();
    assert!(md_text.contains("Отредактированная запись"));
    assert!(!md_text.contains("Секрет в корзине"));

    // Restore into a fresh empty store
    let dst_dir = TempDir::new().unwrap();
    let dst = open_store(dst_dir.path());
    let preview = dst.inspect_journal_export(export_path).unwrap();
    assert!(preview.db_is_empty);
    assert_eq!(preview.messages, 2);
    assert_eq!(preview.trash_messages, 1);

    let restored = dst
        .import_journal_export(
            export_path,
            ExportImportMode::Restore,
            &now(1_700_000_060_000),
        )
        .unwrap();
    assert_eq!(restored.chats_imported, 1);
    assert_eq!(restored.messages_imported, 3);
    assert_eq!(restored.revisions_imported, 1);

    // Restore refused on non-empty DB
    let err = dst
        .import_journal_export(
            export_path,
            ExportImportMode::Restore,
            &now(1_700_000_070_000),
        )
        .unwrap_err();
    assert!(matches!(err, StoreError::ExportRestoreNotEmpty));

    // Merge with diverged message creates a conflict revision
    dst.edit_message(&m1.id, "Локальная правка в dst", &now(1_700_000_080_000))
        .unwrap();
    let merged = dst
        .import_journal_export(
            export_path,
            ExportImportMode::Merge,
            &now(1_700_000_090_000),
        )
        .unwrap();
    assert_eq!(merged.conflicts, 1);
    let revs = dst.list_message_revisions(&m1.id).unwrap();
    assert!(revs.iter().any(|r| r.reason == "conflict"));

    // Copy mode generates fresh IDs and duplicates cleanly
    let copied = dst
        .import_journal_export(export_path, ExportImportMode::Copy, &now(1_700_000_100_000))
        .unwrap();
    assert_eq!(copied.chats_imported, 1);
    assert_eq!(copied.messages_imported, 3);

    // Tampering with a file breaks SHA-256 verification
    let messages_jsonl = export_path.join("data/messages.jsonl");
    let mut raw = fs::read_to_string(&messages_jsonl).unwrap();
    raw.push('\n');
    fs::write(&messages_jsonl, raw).unwrap();
    let tampered = dst.inspect_journal_export(export_path).unwrap_err();
    assert!(matches!(tampered, StoreError::ExportCorrupted));
}

#[test]
fn shared_media_lists_links_and_counts_per_chat_and_all() {
    let dir = TempDir::new().unwrap();
    let store = open_store(dir.path());
    let work = store
        .create_chat("Work", Some("💼"), &now(1_700_000_000_000))
        .unwrap();
    store
        .send_entry(
            INBOX_ID,
            "Read https://rust-lang.org and [guide](https://doc.rust-lang.org/book/)",
            None,
            &[],
            &now(1_700_000_010_000),
        )
        .unwrap();
    store
        .send_entry(
            &work.id,
            "Spec at https://example.com/spec (also `https://ignored.test`)",
            None,
            &[],
            &now(1_700_000_020_000),
        )
        .unwrap();

    let inbox_links = store
        .list_shared_media(Some(INBOX_ID), SharedMediaKind::Links, 50)
        .unwrap();
    assert_eq!(inbox_links.counts.links, 2);
    assert_eq!(inbox_links.items.len(), 2);

    let all_links = store
        .list_shared_media(None, SharedMediaKind::Links, 50)
        .unwrap();
    assert_eq!(all_links.counts.links, 3);
    assert_eq!(all_links.items.len(), 3);
    assert_eq!(
        all_links.items[0].url.as_deref(),
        Some("https://example.com/spec")
    );
}

#[test]
fn tag_explorer_lists_and_renames_or_merges_atomically() {
    let dir = TempDir::new().unwrap();
    let store = open_store(dir.path());
    let m1 = store
        .send_entry(
            INBOX_ID,
            "Мысль #Идея и `#идея`",
            None,
            &[],
            &now(1_700_000_010_000),
        )
        .unwrap();
    let m2 = store
        .send_entry(
            INBOX_ID,
            "Ещё #идея и #план",
            None,
            &[],
            &now(1_700_000_020_000),
        )
        .unwrap();

    let before = store.list_tags(None).unwrap();
    assert_eq!(before[0].tag, "идея");
    assert_eq!(before[0].count, 2);

    // Merge #идея into #план
    let res = store
        .rename_tag("идея", "#план", &now(1_700_000_030_000))
        .unwrap();
    assert_eq!(res.updated, 2);
    assert_eq!(res.skipped, 0);

    let after = store.list_tags(None).unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].tag, "план");
    assert_eq!(after[0].count, 2);

    // Code span stayed untouched and edit revisions were recorded
    let page = store
        .list_messages_page(
            INBOX_ID,
            kinige_store::PageAt::Latest,
            10,
            None,
            &now(1_700_000_040_000),
        )
        .unwrap();
    let updated_m1 = page.messages.iter().find(|m| m.id == m1.id).unwrap();
    assert_eq!(updated_m1.body_md, "Мысль #план и `#идея`");
    assert_eq!(store.list_message_revisions(&m1.id).unwrap().len(), 1);
    assert_eq!(store.list_message_revisions(&m2.id).unwrap().len(), 1);

    // Invalid tag rejected
    assert!(matches!(
        store.rename_tag("план", "123", &now(1_700_000_050_000)),
        Err(StoreError::TagInvalid)
    ));
}

#[test]
fn link_previews_setting_is_off_by_default_and_toggles() {
    let dir = TempDir::new().unwrap();
    let store = open_store(dir.path());
    assert!(!store.link_previews_enabled().unwrap());
    assert_eq!(store.get_settings().unwrap().link_previews, Some(false));
    store.set_link_previews(true).unwrap();
    assert!(store.link_previews_enabled().unwrap());
    assert_eq!(store.get_settings().unwrap().link_previews, Some(true));
}
