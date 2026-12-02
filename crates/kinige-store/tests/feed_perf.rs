//! Performance guards for large feeds (KINIG-47, KINIG-17): verifies that opening a 2000-entry chat stays well inside
//! the 300 ms UI budget (PRD §15) and that deferred startup mirror/maintenance never run before `begin_maintenance`.

#![cfg(test)]

use kinige_domain::groups::INBOX_ID;
use kinige_store::{Now, PageAt, Store, StoreOptions};
use std::time::{Duration, Instant};

#[test]
fn opening_a_2000_entry_chat_page_is_fast() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("journal.db");
    let mut options = StoreOptions::new(&db, None);
    options.start_mirror = false;
    options.start_maintenance = false;
    let store = Store::open_at(options, &Now::at(1_700_000_000_000, "UTC")).unwrap();

    // Seed 2000 entries via Telegram import batching (fast bulk insert matching a real large chat).
    let messages: String = (0..2000)
        .map(|i| {
            let ts = 1_700_000_000 + i * 60;
            format!(
                r#"{{"id":{},"date_unixtime":"{ts}","text":"Journal entry #{i} with #tag{}"}}"#,
                i + 1,
                i % 10
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let json = format!(r#"{{"type":"saved_messages","id":1,"messages":[{messages}]}}"#);
    let parsed = std::sync::Arc::new(kinige_domain::telegram::parse_export(&json).unwrap());
    let chat_keys: Vec<String> = parsed.chats.iter().map(|c| c.id.clone()).collect();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let report = store
        .import_telegram(
            parsed,
            chat_keys,
            kinige_domain::Language::En,
            &Now::at(1_800_000_000_000, "UTC"),
            |_| {},
            stop,
        )
        .unwrap();
    assert_eq!(report.imported, 2000);

    let started = Instant::now();
    let page = store
        .list_messages_page(
            INBOX_ID,
            PageAt::Latest,
            200,
            None,
            &Now::at(1_800_000_000_000, "UTC"),
        )
        .unwrap();
    let elapsed = started.elapsed();

    assert_eq!(page.messages.len(), 200);
    assert!(page.older.is_some());
    assert!(
        elapsed < Duration::from_millis(200),
        "200-entry page read from a 2000-entry chat took {elapsed:?} (budget < 200 ms)"
    );
}

#[test]
fn deferred_mirror_waits_for_begin_maintenance_then_flushes_and_shuts_down_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("journal.db");
    let mirror = dir.path().join("mirror");

    // Seed an entry while mirror is off so `mirror_dirty` has a pending day at next startup.
    {
        let mut opts = StoreOptions::new(&db, Some(mirror.clone()));
        opts.start_mirror = false;
        opts.start_maintenance = false;
        let store = Store::open_at(opts, &Now::at(1_700_000_000_000, "UTC")).unwrap();
        store
            .send_message(
                INBOX_ID,
                "deferred startup",
                &Now::at(1_700_000_000_000, "UTC"),
            )
            .unwrap();
    }

    let mut opts = StoreOptions::new(&db, Some(mirror.clone()));
    opts.defer_maintenance = true;
    opts.start_maintenance = false;
    let store = Store::open_at(opts, &Now::at(1_700_000_000_000, "UTC")).unwrap();

    // Before `begin_maintenance`, mirror must not touch disk during cold start.
    std::thread::sleep(Duration::from_millis(120));
    assert!(
        !mirror.exists(),
        "deferred mirror must wait for begin_maintenance before flushing startup marks"
    );

    store.begin_maintenance();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !mirror.join("Inbox/2023/2023-11-14.md").exists() {
        assert!(
            Instant::now() < deadline,
            "mirror did not flush after begin_maintenance"
        );
        std::thread::sleep(Duration::from_millis(15));
    }

    // Orderly shutdown joins cleanly without hanging.
    store.shutdown();
}
