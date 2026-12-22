//! IPC integration tests for Slice 18: strict main-window ACLs, Note Templates CRUD,
//! Journal Statistics & Streaks round-trip, and disabled background auto-indexing guard.

#![cfg(test)]
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::indexing_slicing)]

mod common;

use common::*;
use kinige_domain::groups::INBOX_ID;
use kinige_lib::{CAPTURE_COMMANDS, MAIN_COMMANDS, SETTINGS_COMMANDS};
use serde_json::{Value, json};

const SLICE18_MAIN_COMMANDS: &[&str] = &[
    "get_journal_stats",
    "list_note_templates",
    "save_note_template",
    "delete_note_template",
];

#[test]
fn slice18_window_acls_are_strictly_main_only() {
    let fx = fixture();
    let settings = window(&fx, "settings");
    let capture = window(&fx, "capture");

    for cmd in SLICE18_MAIN_COMMANDS {
        assert!(
            MAIN_COMMANDS.contains(cmd),
            "{cmd} missing from MAIN_COMMANDS"
        );
        assert!(
            !SETTINGS_COMMANDS.contains(cmd),
            "{cmd} leaked into SETTINGS_COMMANDS"
        );
        assert!(
            !CAPTURE_COMMANDS.contains(cmd),
            "{cmd} leaked into CAPTURE_COMMANDS"
        );
        assert!(
            call(&settings, cmd, json!({})).is_err(),
            "{cmd} allowed in settings"
        );
        assert!(
            call(&capture, cmd, json!({})).is_err(),
            "{cmd} allowed in capture"
        );
    }
}

#[test]
fn slice18_templates_and_journal_stats_round_trip() {
    let fx = fixture();
    let main = window(&fx, "main");

    // Starter templates are returned out of the box
    let defaults: Value = call(&main, "list_note_templates", json!({})).expect("list defaults");
    let initial_len = defaults.as_array().unwrap().len();
    assert_eq!(initial_len, 4);

    // Save a custom template
    let saved: Value = call(
        &main,
        "save_note_template",
        json!({
            "template": {
                "id": "tpl-custom",
                "slug": "/Standup",
                "title": "Daily Standup",
                "body": "## Standup {{date}}\n- Yesterday:\n- Today:"
            }
        }),
    )
    .expect("save_note_template");
    assert_eq!(saved["slug"], "standup");

    // Reject invalid slug
    let invalid = call(
        &main,
        "save_note_template",
        json!({
            "template": {
                "id": "tpl-bad",
                "slug": "bad slug",
                "title": "Bad",
                "body": "Body"
            }
        }),
    )
    .unwrap_err();
    assert_eq!(invalid["code"], "template_invalid");

    // Delete custom template
    call(&main, "delete_note_template", json!({"id": "tpl-custom"})).expect("delete_note_template");
    let after: Value = call(&main, "list_note_templates", json!({})).expect("list after delete");
    assert_eq!(after.as_array().unwrap().len(), initial_len);

    // Send & edit messages (also exercises disabled background auto-indexing guard)
    let m1: Value = call(
        &main,
        "send_message",
        json!({"chatId": INBOX_ID, "body": "First stats entry #journal"}),
    )
    .expect("send_message 1");
    let m2: Value = call(
        &main,
        "send_message",
        json!({"chatId": INBOX_ID, "body": "Temporary entry"}),
    )
    .expect("send_message 2");
    let _: Value = call(
        &main,
        "edit_message",
        json!({"id": m1["id"].as_str().unwrap(), "body": "Updated stats entry #journal #v18"}),
    )
    .expect("edit_message");
    call(
        &main,
        "delete_message",
        json!({"id": m2["id"].as_str().unwrap()}),
    )
    .expect("delete_message");

    let stats: Value = call(&main, "get_journal_stats", json!({})).expect("get_journal_stats");
    assert_eq!(stats["totalEntries"], 1);
    assert_eq!(stats["activeDays"], 1);
    assert_eq!(stats["currentStreak"], 1);
    assert_eq!(stats["longestStreak"], 1);
    assert_eq!(stats["last30Days"].as_array().unwrap().len(), 30);
    assert_eq!(stats["byWeekday"].as_array().unwrap().len(), 7);
    assert_eq!(stats["byHour"].as_array().unwrap().len(), 24);
    assert_eq!(stats["topChats"].as_array().unwrap().len(), 1);
    assert_eq!(stats["topTags"].as_array().unwrap().len(), 2);
}
