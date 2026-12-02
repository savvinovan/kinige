//! Slice 14 IPC integration tests: main-only ACLs, end-to-end batch ops, revisions, jump-to-date,
//! random entry, and garbage-argument safety.

#![cfg(test)]

mod common;

use common::*;
use kinige_domain::groups::INBOX_ID;
use kinige_lib::{CAPTURE_COMMANDS, MAIN_COMMANDS, SETTINGS_COMMANDS};
use serde_json::{Value, json};

const SLICE14_COMMANDS: &[&str] = &[
    "delete_messages",
    "restore_messages",
    "move_messages",
    "list_message_revisions",
    "get_date_jump_target",
    "get_random_entry",
];

#[test]
fn slice14_commands_are_main_only_and_denied_to_settings_and_capture() {
    let fixture = fixture();
    let settings = window(&fixture, "settings");
    let capture = window(&fixture, "capture");
    for command in SLICE14_COMMANDS {
        assert!(
            MAIN_COMMANDS.contains(command),
            "{command} missing from MAIN_COMMANDS"
        );
        assert!(
            !SETTINGS_COMMANDS.contains(command),
            "{command} leaked into SETTINGS_COMMANDS"
        );
        assert!(
            !CAPTURE_COMMANDS.contains(command),
            "{command} leaked into CAPTURE_COMMANDS"
        );
        for (label, win) in [("settings", &settings), ("capture", &capture)] {
            let err = call(win, command, args_for(command))
                .expect_err(&format!("{command} must be denied to {label}"));
            assert!(is_acl_denial(&err), "{label} {command}: {err}");
        }
    }
}

#[test]
fn batch_ops_revisions_date_jump_and_random_work_end_to_end_and_reject_garbage() {
    let fixture = fixture();
    let main = window(&fixture, "main");
    let work = call(&main, "create_chat", json!({"title": "Work", "icon": "💼"})).unwrap();
    let work_id = work["id"].as_str().unwrap().to_string();

    let m1 = call(
        &main,
        "send_message",
        json!({"chatId": INBOX_ID, "body": "one"}),
    )
    .unwrap();
    let m2 = call(
        &main,
        "send_message",
        json!({"chatId": INBOX_ID, "body": "two"}),
    )
    .unwrap();
    let id1 = m1["id"].as_str().unwrap().to_string();
    let id2 = m2["id"].as_str().unwrap().to_string();

    // Edit m1 -> revision appears and hasRevisions becomes true.
    let edited = call(
        &main,
        "edit_message",
        json!({"id": id1, "body": "one edited"}),
    )
    .unwrap();
    assert_eq!(edited["hasRevisions"], true);
    let revs = call(&main, "list_message_revisions", json!({"id": id1})).unwrap();
    assert_eq!(revs.as_array().unwrap().len(), 1);
    assert_eq!(revs[0]["bodyMd"], "one");

    // Batch move to Work, then batch delete and batch restore.
    let moved = call(
        &main,
        "move_messages",
        json!({"ids": [id1, id2], "chatId": work_id}),
    )
    .unwrap();
    assert_eq!(moved, 2);
    let deleted = call(&main, "delete_messages", json!({"ids": [id1, id2]})).unwrap();
    assert_eq!(deleted, 2);
    let restored = call(&main, "restore_messages", json!({"ids": [id1, id2]})).unwrap();
    assert_eq!(restored, 2);

    // Date jump and random entry find a live entry in Work.
    let date = m1["journalDate"].as_str().unwrap();
    let target = call(
        &main,
        "get_date_jump_target",
        json!({"chatId": work_id, "date": date}),
    )
    .unwrap();
    assert_eq!(target["chatId"], work_id);
    let random = call(&main, "get_random_entry", json!({"chatId": work_id})).unwrap();
    assert_eq!(random["chatId"], work_id);

    // Garbage inputs fail cleanly with stable error codes.
    assert_eq!(
        call(&main, "list_message_revisions", json!({"id": "missing"})).unwrap_err(),
        json!({"code": "message_not_found"})
    );
    assert_eq!(
        call(
            &main,
            "get_date_jump_target",
            json!({"chatId": INBOX_ID, "date": "bad-date"})
        )
        .unwrap_err(),
        json!({"code": "invalid_date"})
    );
    assert_eq!(
        call(
            &main,
            "move_messages",
            json!({"ids": [id1], "chatId": "missing-chat"})
        )
        .unwrap_err(),
        json!({"code": "chat_not_found"})
    );
    assert_eq!(
        call(&main, "get_random_entry", json!({"chatId": "not-a-chat"})).unwrap_err(),
        json!({"code": "chat_not_found"})
    );
    assert!(call(&main, "delete_messages", json!({"ids": Value::Null})).is_err());
}
