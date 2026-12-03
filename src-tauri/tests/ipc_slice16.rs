//! IPC integration tests for Slice 16: window ACLs, shared media, tag explorer & rename,
//! export session guard, opt-in link previews toggle & disabled fetch guard.

#![cfg(test)]
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::indexing_slicing)]

mod common;

use common::*;
use kinige_domain::groups::INBOX_ID;
use kinige_lib::{CAPTURE_COMMANDS, MAIN_COMMANDS, SETTINGS_COMMANDS};
use serde_json::{Value, json};

const SLICE16_MAIN_COMMANDS: &[&str] = &[
    "export_journal",
    "inspect_journal_export",
    "import_journal_export",
    "list_shared_media",
    "list_tags",
    "rename_tag",
    "fetch_link_preview",
];

const SLICE16_SETTINGS_COMMANDS: &[&str] = &["set_link_previews", "clear_link_preview_cache"];

#[test]
fn slice16_window_acls_are_strictly_isolated() {
    let fx = fixture();
    let main = window(&fx, "main");
    let settings = window(&fx, "settings");
    let capture = window(&fx, "capture");

    for cmd in SLICE16_MAIN_COMMANDS {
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
    for cmd in SLICE16_SETTINGS_COMMANDS {
        assert!(
            SETTINGS_COMMANDS.contains(cmd),
            "{cmd} missing from SETTINGS_COMMANDS"
        );
        assert!(
            !MAIN_COMMANDS.contains(cmd),
            "{cmd} leaked into MAIN_COMMANDS"
        );
        assert!(
            !CAPTURE_COMMANDS.contains(cmd),
            "{cmd} leaked into CAPTURE_COMMANDS"
        );
        assert!(
            call(&main, cmd, json!({})).is_err(),
            "{cmd} allowed in main"
        );
        assert!(
            call(&capture, cmd, json!({})).is_err(),
            "{cmd} allowed in capture"
        );
    }
}

#[test]
fn slice16_main_and_settings_round_trip_works() {
    let fx = fixture();
    let main = window(&fx, "main");
    let settings = window(&fx, "settings");

    let _: Value = call(
        &main,
        "send_message",
        json!({"chatId": INBOX_ID, "body": "Check https://example.com/doc #draft"}),
    )
    .expect("send message");

    let media: Value = call(
        &main,
        "list_shared_media",
        json!({"chatId": INBOX_ID, "kind": "links"}),
    )
    .expect("list_shared_media");
    assert_eq!(media["counts"]["links"], 1);
    assert_eq!(media["items"][0]["url"], "https://example.com/doc");

    let tags: Value = call(&main, "list_tags", json!({})).expect("list_tags");
    assert_eq!(tags[0]["tag"], "draft");

    let renamed: Value = call(
        &main,
        "rename_tag",
        json!({"fromTag": "draft", "toTag": "published"}),
    )
    .expect("rename_tag");
    assert_eq!(renamed["updated"], 1);

    let after: Value = call(&main, "list_tags", json!({})).expect("list_tags after");
    assert_eq!(after[0]["tag"], "published");

    let err = call(&main, "import_journal_export", json!({"mode": "copy"})).unwrap_err();
    assert_eq!(err["code"], "import_session_expired");

    let preview: Value = call(
        &main,
        "fetch_link_preview",
        json!({"url": "https://example.com/doc"}),
    )
    .expect("fetch_link_preview when disabled");
    assert!(preview.is_null());

    call(&settings, "set_link_previews", json!({"enabled": true})).expect("enable previews");
    let s: Value = call(&settings, "get_settings", json!({})).expect("get_settings");
    assert_eq!(s["linkPreviews"], true);
    call(&settings, "clear_link_preview_cache", json!({})).expect("clear cache");
    call(&settings, "set_link_previews", json!({"enabled": false})).expect("disable previews");
}
