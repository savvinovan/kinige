//! Store tests for Slice 18: Note Templates CRUD/limits and Journal Statistics & Streaks.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::indexing_slicing)]

use kinige_domain::groups::INBOX_ID;
use kinige_domain::slice18::MAX_NOTE_TEMPLATES;
use kinige_domain::{Language, MessageFlag, NoteTemplate};
use kinige_store::{Now, Store, StoreError, StoreOptions};
use tempfile::TempDir;

fn open_test_store() -> (TempDir, Store) {
    let dir = TempDir::new().unwrap();
    let mut opts = StoreOptions::new(dir.path().join("kinige.db"), None);
    opts.start_mirror = false;
    opts.start_maintenance = false;
    let store = Store::open_at(opts, &Now::at(1_792_574_100_000, "UTC")).unwrap();
    (dir, store)
}

#[test]
fn note_templates_defaults_crud_validation_and_limits() {
    let (_dir, store) = open_test_store();

    // Defaults are localized before first mutation
    let en = store.list_note_templates(Language::En).unwrap();
    assert_eq!(en.len(), 4);
    assert_eq!(en[0].slug, "morning");
    let ru = store.list_note_templates(Language::Ru).unwrap();
    assert_eq!(ru[0].slug, "утро");

    // Save custom template (strips leading slash and lowercases slug)
    let saved = store
        .save_note_template(
            NoteTemplate {
                id: "custom-1".into(),
                slug: "/Retro".into(),
                title: "Weekly Retro".into(),
                body: "## Retro {{date}}\n- ".into(),
            },
            Language::En,
        )
        .unwrap();
    assert_eq!(saved.slug, "retro");
    assert_eq!(store.list_note_templates(Language::En).unwrap().len(), 5);

    // Duplicate slug on different id is rejected
    let dup = store.save_note_template(
        NoteTemplate {
            id: "custom-2".into(),
            slug: "retro".into(),
            title: "Duplicate".into(),
            body: "Body".into(),
        },
        Language::En,
    );
    assert!(matches!(dup, Err(StoreError::TemplateInvalid)));

    // Updating the same id with the same slug succeeds
    let updated = store
        .save_note_template(
            NoteTemplate {
                id: "custom-1".into(),
                slug: "retro".into(),
                title: "Weekly Retro v2".into(),
                body: "## Updated".into(),
            },
            Language::En,
        )
        .unwrap();
    assert_eq!(updated.title, "Weekly Retro v2");

    // Deleting every template persists empty list (defaults do not reappear)
    for tpl in store.list_note_templates(Language::En).unwrap() {
        store.delete_note_template(&tpl.id, Language::En).unwrap();
    }
    assert!(store.list_note_templates(Language::En).unwrap().is_empty());

    // Limit of MAX_NOTE_TEMPLATES is enforced
    for i in 0..MAX_NOTE_TEMPLATES {
        store
            .save_note_template(
                NoteTemplate {
                    id: format!("id-{i}"),
                    slug: format!("s{i}"),
                    title: format!("Title {i}"),
                    body: format!("Body {i}"),
                },
                Language::En,
            )
            .unwrap();
    }
    let over = store.save_note_template(
        NoteTemplate {
            id: "id-overflow".into(),
            slug: "overflow".into(),
            title: "Too many".into(),
            body: "Body".into(),
        },
        Language::En,
    );
    assert!(matches!(over, Err(StoreError::TemplateLimit)));
}

#[test]
fn journal_stats_streaks_tasks_tags_and_trash_exclusion() {
    let (_dir, store) = open_test_store();

    // Base day: 2026-10-21T10:00:00Z (Wednesday)
    let day0 = 1_792_576_800_000_i64;
    let day_ms = 86_400_000_i64;
    let d_minus_4 = Now::at(day0 - 4 * day_ms, "UTC"); // 2026-10-17
    let d_minus_3 = Now::at(day0 - 3 * day_ms, "UTC"); // 2026-10-18
    let d_minus_2 = Now::at(day0 - 2 * day_ms, "UTC"); // 2026-10-19
    let d_minus_1 = Now::at(day0 - day_ms, "UTC"); // 2026-10-20
    let today = Now::at(day0, "UTC"); // 2026-10-21

    let work = store.create_chat("Work", Some("💼"), &d_minus_4).unwrap();
    let trashed_chat = store
        .create_chat("Disposable", Some("🧪"), &d_minus_4)
        .unwrap();

    // 3-day earlier streak: Oct 17, 18, 19; skip nothing? Let's make Oct 17, 18, 19 + Oct 20 (4-day streak with yesterday grace!)
    store
        .send_entry(INBOX_ID, "Morning thoughts #focus", None, &[], &d_minus_4)
        .unwrap();
    store
        .send_entry(&work.id, "Ship v0.18 #focus #work", None, &[], &d_minus_3)
        .unwrap();
    let task_open = store
        .send_entry(&work.id, "Review PR #work", None, &[], &d_minus_2)
        .unwrap();
    store
        .set_message_flag(&task_open.id, MessageFlag::Task, true, &d_minus_2)
        .unwrap();
    let task_done = store
        .send_entry(&work.id, "Write tests #work", None, &[], &d_minus_1)
        .unwrap();
    store
        .set_message_flag(&task_done.id, MessageFlag::Task, true, &d_minus_1)
        .unwrap();
    store
        .set_message_flag(&task_done.id, MessageFlag::TaskDone, true, &d_minus_1)
        .unwrap();

    // Deleted message should NOT count
    let deleted_msg = store
        .send_entry(INBOX_ID, "Trashed note #ghost", None, &[], &today)
        .unwrap();
    store.delete_message(&deleted_msg.id, &today).unwrap();

    // Message inside a trashed chat should NOT count
    store
        .send_entry(
            &trashed_chat.id,
            "Inside trashed chat #ghost2",
            None,
            &[],
            &today,
        )
        .unwrap();
    store.delete_chat(&trashed_chat.id, &today).unwrap();

    let stats = store.get_journal_stats(&today).unwrap();
    assert_eq!(stats.today, "2026-10-21");
    assert_eq!(stats.total_entries, 4);
    assert_eq!(stats.active_days, 4);
    // Yesterday (Oct 20) was active -> yesterday grace keeps 4-day current streak alive!
    assert_eq!(stats.current_streak, 4);
    assert_eq!(stats.longest_streak, 4);
    assert_eq!(stats.entries_last_7_days, 4);
    assert_eq!(stats.entries_last_30_days, 4);
    assert_eq!(stats.open_tasks, 1);
    assert_eq!(stats.completed_tasks, 1);
    assert_eq!(stats.last_30_days.len(), 30);
    assert_eq!(stats.by_weekday.len(), 7);
    assert_eq!(stats.by_hour.len(), 24);
    assert_eq!(stats.by_hour[10], 4);
    assert_eq!(stats.top_chats.len(), 2);
    assert_eq!(stats.top_chats[0].chat_id, work.id);
    assert_eq!(stats.top_chats[0].entries, 3);
    assert_eq!(stats.top_tags[0].tag, "work");
    assert_eq!(stats.top_tags[0].count, 3);
    assert!(!stats.top_tags.iter().any(|t| t.tag.starts_with("ghost")));
}
