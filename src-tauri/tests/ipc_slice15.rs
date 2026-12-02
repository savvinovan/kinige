//! Slice 15 IPC integration tests: main-only ACLs for smart views, pinned entries, forest reread,
//! and built-in updater commands, plus end-to-end pinning/smart-view/undergrowth round trips.

#![cfg(test)]

mod common;

use common::*;
use kinige_domain::groups::INBOX_ID;
use kinige_lib::{CAPTURE_COMMANDS, MAIN_COMMANDS, SETTINGS_COMMANDS};
use serde_json::{Value, json};

const SLICE15_COMMANDS: &[&str] = &[
    "list_smart_entries",
    "list_pinned_messages",
    "record_forest_reread",
    "check_for_update",
    "install_update",
];

#[test]
fn slice15_commands_are_main_only_and_denied_to_settings_and_capture() {
    let fixture = fixture();
    let settings = window(&fixture, "settings");
    let capture = window(&fixture, "capture");
    for command in SLICE15_COMMANDS {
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
fn pin_smart_views_and_forest_reread_work_end_to_end_over_ipc() {
    let fixture = fixture();
    let main = window(&fixture, "main");

    let sent: Value = call(
        &main,
        "send_message",
        json!({ "chatId": INBOX_ID, "body": "Ship slice 15" }),
    )
    .unwrap();
    let id = sent["id"].as_str().unwrap().to_string();
    let date = sent["journalDate"].as_str().unwrap().to_string();

    // Pin the entry via set_message_flag and verify list_pinned_messages.
    let pinned: Value = call(
        &main,
        "set_message_flag",
        json!({ "id": id, "flag": "pinned", "on": true }),
    )
    .unwrap();
    assert!(pinned["pinnedAt"].is_i64());

    let pinned_list: Value =
        call(&main, "list_pinned_messages", json!({ "chatId": INBOX_ID })).unwrap();
    assert_eq!(pinned_list.as_array().unwrap().len(), 1);
    assert_eq!(pinned_list[0]["id"], id);

    // Mark as favorite + task and verify smart views.
    call(
        &main,
        "set_message_flag",
        json!({ "id": id, "flag": "favorite", "on": true }),
    )
    .unwrap();
    call(
        &main,
        "set_message_flag",
        json!({ "id": id, "flag": "task", "on": true }),
    )
    .unwrap();

    let smart: Value = call(
        &main,
        "list_smart_entries",
        json!({ "kind": "tasks_open", "limit": 20 }),
    )
    .unwrap();
    assert_eq!(smart["favoritesCount"], 1);
    assert_eq!(smart["openTasksCount"], 1);
    assert_eq!(smart["items"].as_array().unwrap().len(), 1);

    // Record forest reread and verify invalid date is rejected.
    let _: Value = call(&main, "record_forest_reread", json!({ "date": date })).unwrap();
    let bad = call(
        &main,
        "record_forest_reread",
        json!({ "date": "2026-02-30" }),
    )
    .unwrap_err();
    assert_eq!(bad["code"], "invalid_date");
}
