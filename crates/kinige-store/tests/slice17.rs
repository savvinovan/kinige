//! Integration tests for Slice 17: chat trash (delete/restore/purge + Inbox guard + tombstones)
//! and semantic search store helpers (default-off settings, `ai_excluded` privacy boundary, filters).

#![allow(clippy::expect_used, clippy::unwrap_used)]

use kinige_domain::groups::INBOX_ID;
use kinige_domain::{SearchFilters, SemanticModel};
use kinige_store::{Now, Store, StoreError, StoreOptions};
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
fn chat_delete_restore_and_purge_lifecycle() {
    let dir = TempDir::new().unwrap();
    let store = open_store(dir.path());

    // Inbox cannot be deleted, restored, or purged
    assert!(matches!(
        store.delete_chat(INBOX_ID, &now(1_700_000_000_000)),
        Err(StoreError::InboxProtected)
    ));
    assert!(matches!(
        store.purge_chat(INBOX_ID, &now(1_700_000_000_000)),
        Err(StoreError::InboxProtected)
    ));

    let work = store
        .create_chat("Работа", Some("💼"), &now(1_700_000_001_000))
        .unwrap();
    let msg = store
        .send_entry(
            &work.id,
            "Запись в рабочем чате #работа",
            None,
            &[],
            &now(1_700_000_002_000),
        )
        .unwrap();

    // Live chat cannot be purged directly
    assert!(matches!(
        store.purge_chat(&work.id, &now(1_700_000_003_000)),
        Err(StoreError::NotInTrash)
    ));

    // Delete chat -> disappears from live list, appears in trashed chats with message count 1,
    // bumps sidebar trash_count, and blocks live_message_chat / list_messages_page
    store
        .delete_chat(&work.id, &now(1_700_000_004_000))
        .unwrap();
    let sidebar = store.sidebar().unwrap();
    assert!(!sidebar.chats.iter().any(|c| c.id == work.id));
    assert_eq!(sidebar.trash_count, 1);
    assert!(matches!(
        store.live_message_chat(&msg.id),
        Err(StoreError::MessageNotFound)
    ));
    assert!(matches!(
        store.list_messages_page(
            &work.id,
            kinige_store::PageAt::Latest,
            20,
            None,
            &now(1_700_000_005_000)
        ),
        Err(StoreError::ChatNotFound)
    ));
    let trashed = store.list_trashed_chats(&now(1_700_000_005_000)).unwrap();
    assert_eq!(trashed.len(), 1);
    assert_eq!(trashed[0].id, work.id);
    assert_eq!(trashed[0].message_count, 1);
    assert_eq!(trashed[0].days_left, 30);

    // Search and tags exclude trashed chats
    let search = store
        .search("рабочем", &SearchFilters::default(), None, 10)
        .unwrap();
    assert!(search.hits.is_empty());
    assert!(store.list_tags(None).unwrap().is_empty());

    // Restore chat -> returns to live list and search finds its entry again
    let restored = store
        .restore_chat(&work.id, &now(1_700_000_006_000))
        .unwrap();
    assert_eq!(restored.id, work.id);
    assert!(
        store
            .list_trashed_chats(&now(1_700_000_007_000))
            .unwrap()
            .is_empty()
    );
    let search = store
        .search("рабочем", &SearchFilters::default(), None, 10)
        .unwrap();
    assert_eq!(search.hits.len(), 1);
    assert_eq!(search.hits[0].message.id, msg.id);

    // Delete and permanently purge chat -> removed from DB and trashed list
    store
        .delete_chat(&work.id, &now(1_700_000_008_000))
        .unwrap();
    store.purge_chat(&work.id, &now(1_700_000_009_000)).unwrap();
    assert!(
        store
            .list_trashed_chats(&now(1_700_000_010_000))
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        store.restore_chat(&work.id, &now(1_700_000_011_000)),
        Err(StoreError::ChatNotFound)
    ));
}

#[test]
fn semantic_settings_and_ai_excluded_privacy_boundary() {
    let dir = TempDir::new().unwrap();
    let store = open_store(dir.path());

    // Off by default
    assert!(!store.semantic_search_enabled().unwrap());
    assert_eq!(store.get_settings().unwrap().semantic_search, Some(false));
    assert_eq!(
        store.semantic_model().unwrap(),
        SemanticModel::TextEmbedding3Small
    );
    assert!(!store.openrouter_key_saved().unwrap());

    store.set_semantic_search(true).unwrap();
    store.set_semantic_model(SemanticModel::BgeM3).unwrap();
    store.set_openrouter_key_saved(true).unwrap();
    assert!(store.semantic_search_enabled().unwrap());
    assert_eq!(store.semantic_model().unwrap(), SemanticModel::BgeM3);
    assert!(store.openrouter_key_saved().unwrap());

    // Entries in live non-AI-excluded chats are candidates; trashed entries are excluded
    let public_msg = store
        .send_entry(
            INBOX_ID,
            "Мысли про архитектуру распределённых систем",
            None,
            &[],
            &now(1_700_000_001_000),
        )
        .unwrap();
    let trashed_msg = store
        .send_entry(
            INBOX_ID,
            "Удалённая заметка",
            None,
            &[],
            &now(1_700_000_002_000),
        )
        .unwrap();
    store
        .delete_message(&trashed_msg.id, &now(1_700_000_003_000))
        .unwrap();

    // Private chat marked ai_excluded must NEVER appear in semantic candidates
    let secret_chat = store
        .create_chat("Личное", Some("🔒"), &now(1_700_000_004_000))
        .unwrap();
    let secret_msg = store
        .send_entry(
            &secret_chat.id,
            "Секретная запись",
            None,
            &[],
            &now(1_700_000_005_000),
        )
        .unwrap();
    // Mark chat ai_excluded directly in SQL (same flag synced via chat privacy group)
    {
        let conn = rusqlite::Connection::open(dir.path().join("kinige.db")).unwrap();
        conn.execute(
            "UPDATE chat SET ai_excluded = 1 WHERE id = ?1",
            [&secret_chat.id],
        )
        .unwrap();
    }

    let candidates = store.list_semantic_candidates().unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].id, public_msg.id);
    assert!(!candidates.iter().any(|c| c.id == secret_msg.id));
    assert!(!candidates.iter().any(|c| c.id == trashed_msg.id));
    assert_eq!(store.count_semantic_candidates().unwrap(), 1);

    // load_semantic_hits preserves caller rank order, strictly excludes ai_excluded and trashed entries,
    // and matches FTS5 `filters.tasks` semantics (both open and completed tasks)
    let task_msg = store
        .send_entry(
            INBOX_ID,
            "Завершённая задача по архитектуре",
            None,
            &[],
            &now(1_700_000_006_000),
        )
        .unwrap();
    store
        .set_message_flag(
            &task_msg.id,
            kinige_domain::MessageFlag::Task,
            true,
            &now(1_700_000_007_000),
        )
        .unwrap();
    store
        .set_message_flag(
            &task_msg.id,
            kinige_domain::MessageFlag::TaskDone,
            true,
            &now(1_700_000_008_000),
        )
        .unwrap();

    let hits = store
        .load_semantic_hits(
            &[
                secret_msg.id.clone(),
                public_msg.id.clone(),
                trashed_msg.id.clone(),
            ],
            "архитектура",
            &SearchFilters::default(),
        )
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].message.id, public_msg.id);

    let task_hits = store
        .load_semantic_hits(
            &[task_msg.id.clone(), public_msg.id.clone()],
            "задача",
            &SearchFilters {
                tasks: true,
                ..SearchFilters::default()
            },
        )
        .unwrap();
    assert_eq!(task_hits.len(), 1);
    assert_eq!(task_hits[0].message.id, task_msg.id);
}

#[test]
fn purge_expired_removes_chats_trashed_over_30_days_ago() {
    let dir = TempDir::new().unwrap();
    let store = open_store(dir.path());
    let t0 = 1_700_000_000_000i64;
    let day = 86_400_000i64;

    let old_chat = store.create_chat("Старый", Some("🗂️"), &now(t0)).unwrap();
    let fresh_chat = store
        .create_chat("Свежий", Some("✨"), &now(t0 + 1000))
        .unwrap();
    store
        .send_entry(&old_chat.id, "Старая запись", None, &[], &now(t0 + 2000))
        .unwrap();
    store.delete_chat(&old_chat.id, &now(t0 + 3000)).unwrap();
    store
        .delete_chat(&fresh_chat.id, &now(t0 + 25 * day))
        .unwrap();

    let purged = store.purge_expired(&now(t0 + 31 * day)).unwrap();
    assert_eq!(purged, 1);

    let remaining = store.list_trashed_chats(&now(t0 + 31 * day)).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, fresh_chat.id);
    assert!(matches!(
        store.restore_chat(&old_chat.id, &now(t0 + 31 * day)),
        Err(StoreError::ChatNotFound)
    ));
}

fn wait_mirror_idle(store: &Store) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while store.get_settings().unwrap().mirror.pending_days > 0
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(store.get_settings().unwrap().mirror.pending_days, 0);
}

#[test]
fn delete_chat_cleans_markdown_mirror_without_creating_uuid_folder() {
    let dir = TempDir::new().unwrap();
    let mirror_dir = dir.path().join("mirror");
    let mut opts = StoreOptions::new(dir.path().join("kinige.db"), Some(mirror_dir.clone()));
    opts.start_mirror = true;
    opts.start_maintenance = false;
    let store = Store::open(opts).expect("open store with mirror");
    let t0 = 1_700_000_000_000i64;

    let work = store.create_chat("WorkNotes", None, &now(t0)).unwrap();
    store
        .send_entry(&work.id, "Hello mirror world", None, &[], &now(t0 + 1000))
        .unwrap();
    wait_mirror_idle(&store);
    let work_dir = mirror_dir.join("WorkNotes");
    assert!(work_dir.is_dir(), "expected mirror folder for live chat");

    store.delete_chat(&work.id, &now(t0 + 2000)).unwrap();
    wait_mirror_idle(&store);

    assert!(
        !work_dir.exists(),
        "mirror folder for deleted chat must be cleaned up"
    );
    assert!(
        !mirror_dir.join(&work.id).exists(),
        "mirror must never create a raw UUID folder for a deleted chat"
    );
}
