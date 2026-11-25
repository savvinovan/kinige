//! The upgrade path (KINIG-103): a database of every old schema version, made by `db_at_version` (the first `n` real entries of
//! the migration list), is opened by the current store and ends with the same schema as a database created today, compared
//! as data through `sqlite_master`. The pinned hashes of the migration texts are in `src/schema/tests.rs`.

// The root of the integration tests is entirely test code: `cfg(test)` gives helpers outside #[test] the same
// clippy.toml relaxations (unwrap/expect/panic/indexing) as the tests in src/.
#![cfg(test)]

mod common;

use common::old_db::downgrade_to;
use common::*;
use kinige_domain::TextSize;
use kinige_domain::backup::pre_migration_name;
use kinige_domain::groups::INBOX_ID;
use kinige_store::{LATEST_VERSION, Store, StoreError, backups_dir, db_at_version, utc_stamp};
use rusqlite::Connection;
use std::fs;
use std::path::Path;

/// `(type, name, table, sql)` of every object in the database, in a fixed order.
type Schema = Vec<(String, String, String, Option<String>)>;

#[test]
fn every_old_version_upgrades_to_the_schema_of_a_fresh_database() {
    let fresh = tempfile::tempdir().unwrap();
    drop(open_without_mirror(fresh.path()));
    let expected = schema_of(&db_path(fresh.path()));
    assert_eq!(user_version(&db_path(fresh.path())), LATEST_VERSION);
    assert!(
        expected.len() > 30,
        "the fresh schema was read: {}",
        expected.len()
    );

    for version in 1..=LATEST_VERSION {
        let dir = tempfile::tempdir().unwrap();
        db_at_version(&db_path(dir.path()), version).unwrap();
        assert_eq!(user_version(&db_path(dir.path())), version);
        if version < LATEST_VERSION {
            assert_ne!(
                schema_of(&db_path(dir.path())),
                expected,
                "schema {version} is an old one"
            );
        }
        drop(open_without_mirror(dir.path()));
        assert_eq!(
            user_version(&db_path(dir.path())),
            LATEST_VERSION,
            "from schema {version}"
        );
        assert_eq!(
            schema_of(&db_path(dir.path())),
            expected,
            "upgraded from schema {version}"
        );
    }
}

#[test]
fn an_old_database_is_never_made_from_nothing_or_over_something() {
    let dir = tempfile::tempdir().unwrap();
    for bad in [i64::MIN, -1, 0, LATEST_VERSION + 1, i64::MAX] {
        let path = dir
            .path()
            .join(format!("bad{}.db", bad.unsigned_abs() % 1000));
        assert!(db_at_version(&path, bad).is_err(), "version {bad}");
        assert!(!path.exists(), "nothing is created for version {bad}");
    }
    let path = dir.path().join("there.db");
    db_at_version(&path, 3).unwrap();
    assert!(
        db_at_version(&path, 4).is_err(),
        "an existing database is not touched"
    );
    assert_eq!(user_version(&path), 3);
}

#[test]
fn from_version_four_the_old_database_keeps_an_intact_search_index_across_the_migration() {
    for version in 3..LATEST_VERSION {
        let dir = tempfile::tempdir().unwrap();
        {
            let store = open_without_mirror(dir.path());
            store.send_message(INBOX_ID, "книга", &moscow(T0)).unwrap();
        }
        downgrade_to(dir.path(), version);
        let conn = Connection::open(db_path(dir.path())).unwrap();
        let mark: Option<String> = conn
            .query_row(
                "SELECT value FROM app_setting WHERE key = 'search_index_version'",
                [],
                |r| r.get(0),
            )
            .ok();
        if version < 4 {
            assert_eq!(mark, None, "schema {version} has no index and no mark");
        } else {
            assert!(mark.is_some(), "schema {version} keeps the mark");
            let found: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM search_fts WHERE search_fts MATCH 'книг*'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(found, 1, "schema {version} has the entry in its index");
            // FTS5 checks its own structure; it fails if the copied index is damaged.
            conn.execute(
                "INSERT INTO search_fts(search_fts) VALUES('integrity-check')",
                [],
            )
            .unwrap_or_else(|error| panic!("schema {version}: the index is damaged: {error}"));
        }
        drop(conn);
        let store = open_without_mirror(dir.path());
        let hits = store
            .search("книга", &Default::default(), None, 10)
            .unwrap()
            .hits;
        assert_eq!(hits.len(), 1, "from schema {version}");
        assert_eq!(
            store.search_heal_count(),
            0,
            "from schema {version}: the index was not rebuilt"
        );
    }
}

#[test]
fn a_populated_v11_journal_upgrades_only_after_a_readable_backup() {
    let dir = tempfile::tempdir().unwrap();
    let message_id = {
        let store = open_without_mirror(dir.path());
        let now = moscow(T0);
        let entry = store.send_message(INBOX_ID, "Legacy note", &now).unwrap();
        let purged = store.send_message(INBOX_ID, "Purged note", &now).unwrap();
        store.delete_message(&purged.id, &now).unwrap();
        store.purge_message(&purged.id, &now).unwrap();
        store
            .save_chat_draft(INBOX_ID, "Local draft", Some(&entry.id), &now)
            .unwrap();
        store.set_text_size(TextSize::Large).unwrap();
        entry.id
    };
    downgrade_to(dir.path(), 11);
    let path = db_path(dir.path());
    let old = Connection::open(&path).unwrap();
    old.execute(
        "UPDATE message SET groups_raw = json_set(json_remove(groups_raw, '$.body.vv', '$.placement.vv'), \
         '$.future', json('{\"n\":1e+30,\"s\":\"new\"}')), \
         hlc_json = json_set(hlc_json, '$.future', json_extract(hlc_json, '$.core')) WHERE id = ?1",
        [&message_id],
    ).unwrap();
    let expected = legacy_rows(&old);
    assert!(expected[0].contains(r#""future":{"n":1e+30,"s":"new"}"#));
    assert!(expected[1].contains(r#""future":"#));
    assert_eq!(expected[2], "large");
    assert_eq!(expected[3], "Local draft");
    assert_eq!(expected[4], message_id);
    assert!(expected[5].contains(r#""deleted":"#));
    drop(old);

    let backup_dir = backups_dir(&path);
    let mut interactive = options(dir.path());
    interactive.require_migration_confirmation = true;
    assert!(matches!(
        Store::open_at(interactive, &moscow(T0)),
        Err(StoreError::UpgradeRequired)
    ));
    assert_eq!(user_version(&path), 11);
    assert!(!backup_dir.exists());
    fs::write(&backup_dir, b"backup path intentionally blocked").unwrap();
    let error = Store::open_at(options(dir.path()), &moscow(T0))
        .err()
        .unwrap();
    assert!(matches!(error, StoreError::MigrationBackupFailed));
    assert_eq!(user_version(&path), 11);
    let old = Connection::open(&path).unwrap();
    assert!(old.prepare("SELECT op_id FROM change_outbox").is_err());
    assert_eq!(legacy_rows(&old), expected);
    drop(old);
    fs::remove_file(&backup_dir).unwrap();

    let store = open_without_mirror(dir.path());
    assert_eq!(user_version(&path), LATEST_VERSION);
    assert_eq!(legacy_rows(&Connection::open(&path).unwrap()), expected);
    assert!(store.sync_outbox(10).unwrap().is_empty());
    let copy = backup_dir.join(pre_migration_name(11, &utc_stamp(T0)));
    let old_copy =
        Connection::open_with_flags(&copy, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(user_version(&copy), 11);
    assert_eq!(legacy_rows(&old_copy), expected);
    let integrity: String = old_copy
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
}

fn legacy_rows(conn: &Connection) -> [String; 6] {
    [
        "SELECT groups_raw FROM message",
        "SELECT hlc_json FROM message",
        "SELECT value FROM app_setting WHERE key = 'text_size'",
        "SELECT body FROM draft",
        "SELECT reply_to_id FROM draft",
        "SELECT purged_of FROM tombstone WHERE entity = 'message'",
    ]
    .map(|sql| conn.query_row(sql, [], |row| row.get(0)).unwrap())
}

fn schema_of(path: &Path) -> Schema {
    Connection::open(path)
        .unwrap()
        .prepare("SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn user_version(path: &Path) -> i64 {
    Connection::open(path)
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}
