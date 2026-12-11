//! IPC integration tests for Slice 17: window ACLs, chat trash round-trip (delete/restore/purge),
//! and opt-in semantic search settings/key vault/disabled search guard.

#![cfg(test)]
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::indexing_slicing)]

mod common;

use common::*;
use kinige_domain::groups::INBOX_ID;
use kinige_lib::{CAPTURE_COMMANDS, MAIN_COMMANDS, SETTINGS_COMMANDS};
use serde_json::{Value, json};

const SLICE17_MAIN_COMMANDS: &[&str] = &[
    "delete_chat",
    "restore_chat",
    "list_trashed_chats",
    "purge_chat",
    "search_semantic",
];

const SLICE17_SETTINGS_COMMANDS: &[&str] = &[
    "get_semantic_status",
    "set_semantic_search",
    "set_semantic_model",
    "set_openrouter_key",
    "clear_openrouter_key",
    "rebuild_semantic_index",
    "clear_semantic_index",
];

#[test]
fn slice17_window_acls_are_strictly_isolated() {
    let fx = fixture();
    let main = window(&fx, "main");
    let settings = window(&fx, "settings");
    let capture = window(&fx, "capture");

    for cmd in SLICE17_MAIN_COMMANDS {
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
    for cmd in SLICE17_SETTINGS_COMMANDS {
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
fn slice17_chat_trash_and_semantic_settings_round_trip() {
    let fx = fixture();
    let main = window(&fx, "main");
    let settings = window(&fx, "settings");

    // Inbox cannot be deleted
    let err = call(&main, "delete_chat", json!({"id": INBOX_ID})).unwrap_err();
    assert_eq!(err["code"], "inbox_protected");

    // Create, delete, list trashed, restore, delete again, purge
    let chat: Value =
        call(&main, "create_chat", json!({"title": "Temp", "icon": "🧪"})).expect("create_chat");
    let cid = chat["id"].as_str().unwrap();
    let _: Value = call(
        &main,
        "send_message",
        json!({"chatId": cid, "body": "Заметка о распределённых базах"}),
    )
    .expect("send_message");
    call(&main, "delete_chat", json!({"id": cid})).expect("delete_chat");
    let trashed: Value = call(&main, "list_trashed_chats", json!({})).expect("list_trashed_chats");
    assert_eq!(trashed.as_array().unwrap().len(), 1);
    assert_eq!(trashed[0]["messageCount"], 1);

    let restored: Value = call(&main, "restore_chat", json!({"id": cid})).expect("restore_chat");
    assert_eq!(restored["id"], cid);
    call(&main, "delete_chat", json!({"id": cid})).expect("delete_chat 2");
    call(&main, "purge_chat", json!({"id": cid})).expect("purge_chat");
    let trashed_after: Value =
        call(&main, "list_trashed_chats", json!({})).expect("list_trashed_chats after");
    assert!(trashed_after.as_array().unwrap().is_empty());

    // Semantic search starts off, refuses enabling without a key, stores key in vault, never makes network calls when disabled
    let status: Value = call(&settings, "get_semantic_status", json!({})).expect("status");
    assert_eq!(status["enabled"], false);
    assert_eq!(status["hasKey"], false);

    let err = call(&settings, "set_semantic_search", json!({"enabled": true})).unwrap_err();
    assert_eq!(err["code"], "open_router_key_missing");

    let err = call(&settings, "set_openrouter_key", json!({"key": "bad"})).unwrap_err();
    assert_eq!(err["code"], "open_router_key_invalid");

    call(
        &settings,
        "set_openrouter_key",
        json!({"key": "test-openrouter-placeholder-token"}),
    )
    .expect("save key");
    call(&settings, "set_semantic_search", json!({"enabled": true})).expect("enable");
    call(&settings, "set_semantic_model", json!({"model": "bge_m3"})).expect("model");
    let s2: Value = call(&settings, "get_semantic_status", json!({})).expect("status 2");
    assert_eq!(s2["enabled"], true);
    assert_eq!(s2["hasKey"], true);
    assert_eq!(s2["model"], "bge_m3");

    // Disable & search_semantic returns local FTS5 cleanly without network
    call(&settings, "set_semantic_search", json!({"enabled": false})).expect("disable");
    let _: Value = call(
        &main,
        "send_message",
        json!({"chatId": INBOX_ID, "body": "Квантовые вычисления"}),
    )
    .expect("send inbox");
    let page: Value = call(
        &main,
        "search_semantic",
        json!({"query": "Квантовые", "filters": {"favorite": false, "tasks": false}}),
    )
    .expect("search_semantic disabled");
    assert_eq!(page["hits"].as_array().unwrap().len(), 1);
    assert_eq!(page["degraded"], false);

    call(&settings, "clear_openrouter_key", json!({})).expect("clear key");
    let s3: Value = call(&settings, "get_semantic_status", json!({})).expect("status 3");
    assert_eq!(s3["hasKey"], false);
    assert_eq!(s3["enabled"], false);
}
