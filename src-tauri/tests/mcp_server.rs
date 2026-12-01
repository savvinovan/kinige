//! The MCP server in the app process (ADR-0009, slice 4a) over real sockets: the handshake, the tool list by mode,
//! calls, two clients, turned-off access, a uniform `not_found`, the frame limit, garbage on the wire, "windows do not pop up".

// The whole root of the integration tests is test code: `cfg(test)` gives helpers outside #[test] the same relaxations
// of clippy.toml (unwrap/expect/panic/indexing) as the tests in src/.
#![cfg(test)]
// The MCP server is a Unix socket; there is none on Windows (slice 10a).
#![cfg(unix)]

mod common;

use common::mcp::*;
use kinige_domain::AgentMode;
use kinige_domain::groups::INBOX_ID;
use kinige_lib::capture::ENTRIES_CHANGED;
use kinige_lib::recovery::Recovery;
use kinige_store::Now;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tauri::{Listener, Manager};

const READ_TOOLS: [&str; 6] = [
    "list_chats",
    "search",
    "get_entries",
    "on_this_day",
    "get_entry",
    "get_settings",
];

fn log_tools(mcp: &Mcp) -> Vec<(String, String, String)> {
    let page = mcp.store().agent_log_page(None).unwrap();
    page.rows
        .into_iter()
        .rev()
        .map(|row| (row.client, row.tool, row.outcome))
        .collect()
}

fn wait_for(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("did not wait for: {what}");
}

#[test]
fn handshake_lists_tools_by_mode_and_two_clients_work_at_once() {
    let mcp = mcp(AgentMode::Read, &[INBOX_ID]);
    let mut a = mcp.client();
    let mut b = mcp.client();
    let hello = a.handshake("Client A");
    assert_eq!(hello["result"]["serverInfo"]["name"], "kinige");
    assert!(
        hello["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("model provider")
    );
    b.handshake("Client B");
    assert_eq!(a.tool_names(), READ_TOOLS);
    let tools = a.request("tools/list", json!({}));
    assert!(
        tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["annotations"]["readOnlyHint"] == true)
    );
    // Simultaneous calls from two clients.
    let (ra, rb) = std::thread::scope(|scope| {
        let ha = scope.spawn(|| a.call("list_chats", json!({})));
        let hb = scope.spawn(|| b.call("list_chats", json!({})));
        (ha.join().unwrap(), hb.join().unwrap())
    });
    assert!(!ra.0 && !rb.0);
    // The "read and write" mode gives all ten tools (after a new connection).
    mcp.store().set_agent_mode(AgentMode::ReadWrite).unwrap();
    let mut c = mcp.client();
    c.handshake("Client C");
    assert_eq!(c.tool_names().len(), 10);
    // The log: one connect row per client.
    let connects = log_tools(&mcp)
        .into_iter()
        .filter(|(_, tool, _)| tool == "connect")
        .count();
    assert_eq!(connects, 3);
    drop((a, b, c));
    wait_for("three disconnect rows", || {
        log_tools(&mcp)
            .iter()
            .filter(|(_, tool, _)| tool == "disconnect")
            .count()
            == 3
    });
}

#[test]
fn disabled_access_shows_only_the_tools_and_instructions_and_refuses_every_call() {
    let mcp = mcp(AgentMode::ReadWrite, &[INBOX_ID]);
    mcp.store()
        .send_message(INBOX_ID, "секретная запись", &Now::system())
        .unwrap();
    mcp.store().set_agent_enabled(false).unwrap();
    let mut client = mcp.client();
    let hello = client.handshake("Claude");
    assert!(hello["result"]["instructions"].is_string());
    assert_eq!(
        client.tool_names().len(),
        10,
        "the list is visible, it holds no data"
    );
    for (tool, arguments) in [
        ("list_chats", json!({})),
        ("search", json!({"query": "секретная"})),
        ("add_entry", json!({"text": "x"})),
    ] {
        let (is_error, text) = client.call(tool, arguments);
        assert!(
            is_error && text.starts_with("mcp_disabled"),
            "{tool}: {text}"
        );
        assert!(!text.contains("секретная"));
    }
    let count: i64 = rusqlite::Connection::open(mcp.fixture.data.path().join("kinige.db"))
        .unwrap()
        .query_row("SELECT COUNT(*) FROM message", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn a_write_works_end_to_end_notifies_the_window_and_never_shows_or_focuses_it() {
    let mcp = mcp(AgentMode::ReadWrite, &[INBOX_ID]);
    let window = common::window(&mcp.fixture, "main");
    let visible_before = window.is_visible().unwrap();
    let focused_before = window.is_focused().unwrap();
    let events = Arc::new(AtomicUsize::new(0));
    let counter = events.clone();
    window.listen(ENTRIES_CHANGED, move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    let mut client = mcp.client();
    client.handshake("Claude Desktop");
    let (is_error, text) = client.call("add_entry", json!({"text": "Итоги встречи", "task": true}));
    assert!(!is_error, "{text}");
    let reply: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(reply["entry"]["origin"], "agent");
    let id = reply["entry"]["id"].as_str().unwrap();
    wait_for("the \"entries changed\" event", || {
        events.load(Ordering::SeqCst) >= 1
    });
    let (_, done) = client.call("set_task_done", json!({"id": id, "done": true}));
    assert!(done.contains("\"done\":true"), "{done}");
    let (error, refused) = client.call(
        "append_to_last_entry",
        json!({"text": "ещё", "chat_id": "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d"}),
    );
    assert!(error && refused.starts_with("not_found"));
    // The window was not brought forward and did not get focus.
    assert_eq!(window.is_visible().unwrap(), visible_before);
    assert_eq!(window.is_focused().unwrap(), focused_before);
    let rows = log_tools(&mcp);
    assert!(
        rows.iter()
            .any(|(client, tool, outcome)| client == "Claude Desktop"
                && tool == "add_entry"
                && outcome == "ok")
    );
}

#[test]
fn not_found_is_the_same_text_for_closed_excluded_deleted_and_missing() {
    let mcp = mcp(AgentMode::ReadWrite, &[INBOX_ID]);
    let store = mcp.store();
    let now = Now::system();
    let secret = store.create_chat("Секретный", None, &now).unwrap().id;
    let in_secret = store.send_message(&secret, "закрыто", &now).unwrap().id;
    let trashed = store.send_message(INBOX_ID, "в корзине", &now).unwrap().id;
    store.delete_message(&trashed, &now).unwrap();
    let mut client = mcp.client();
    client.handshake("Claude");
    let missing = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d";
    let mut texts = Vec::new();
    for (tool, arguments) in [
        ("get_entry", json!({"id": in_secret})),
        ("get_entry", json!({"id": trashed})),
        ("get_entry", json!({"id": missing})),
        ("search", json!({"query": "закрыто", "chat_id": secret})),
        (
            "get_entries",
            json!({"date": "2026-10-21", "chat_id": missing}),
        ),
        ("add_entry", json!({"text": "x", "chat_id": secret})),
        (
            "append_to_last_entry",
            json!({"text": "x", "chat_id": missing}),
        ),
        ("set_task_done", json!({"id": in_secret, "done": true})),
    ] {
        let (is_error, text) = client.call(tool, arguments);
        assert!(is_error, "{tool}");
        texts.push(text);
    }
    assert!(
        texts
            .iter()
            .all(|text| text == &texts[0] && text.starts_with("not_found")),
        "{texts:?}"
    );
}

#[path = "mcp_server/hardening.rs"]
mod hardening;
