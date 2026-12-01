//! Frame-limit, garbage, recovery, reconnect-marker, and lifecycle tests for the MCP server (split from `tests/mcp_server.rs`, KINIG-51).

use super::*;

#[test]
fn a_frame_over_4_mib_closes_the_connection_and_the_server_lives_on() {
    let mcp = mcp(AgentMode::Read, &[INBOX_ID]);
    let mut client = mcp.client();
    client.handshake("Big");
    let huge = format!(
        r#"{{"jsonrpc":"2.0","id":99,"method":"tools/call","params":{{"name":"{}"}}}}"#,
        "x".repeat(4 * 1024 * 1024 + 100)
    );
    // The server closes the connection without reading the frame to the end: the write may be cut off, the read may end with RST.
    client.send_raw_lossy(huge.as_bytes());
    assert!(client.closed_by_server());
    let mut again = mcp.client();
    again.handshake("Next");
    assert!(!again.call("list_chats", json!({})).0);
}

#[test]
fn garbage_on_the_wire_never_breaks_the_server_or_writes_anything() {
    let mcp = mcp(AgentMode::ReadWrite, &[INBOX_ID]);
    let mut client = mcp.client();
    client.send_raw(b"\xff\xfe\x00 not json at all");
    client.send_raw(br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":"#);
    client.send_raw(br#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"clientInfo":5}}"#);
    client.send_raw(b"[1,2,3]");
    client.send_raw(b"{}");
    // After garbage the handshake and a call work on the same connection or on a new one.
    let mut fresh = mcp.client();
    fresh.handshake("Fine");
    for (tool, arguments) in [
        ("add_entry", json!({"text": 5})),
        ("add_entry", json!({})),
        ("search", json!({"query": ["a"]})),
        ("get_entry", json!({"id": "../../etc/passwd"})),
        ("set_task_done", json!({"id": "x", "done": "yes"})),
        ("no_such_tool", json!({})),
    ] {
        let (is_error, text) = fresh.call(tool, arguments);
        assert!(
            is_error && (text.starts_with("invalid_argument") || text.contains("tool")),
            "{tool}: {text}"
        );
    }
    assert_eq!(
        mcp.store()
            .list_messages(INBOX_ID, None, 10, &Now::system())
            .unwrap()
            .messages
            .len(),
        0
    );
}

#[test]
fn journal_unavailable_when_corruption_was_found() {
    let mcp = mcp(AgentMode::Read, &[INBOX_ID]);
    let mut client = mcp.client();
    client.handshake("Claude");
    assert!(!client.call("list_chats", json!({})).0);
    mcp.fixture
        .app
        .state::<Recovery>()
        .corruption_flag()
        .store(true, Ordering::SeqCst);
    let (is_error, text) = client.call("list_chats", json!({}));
    assert!(
        is_error && text.starts_with("journal_unavailable"),
        "{text}"
    );
    // The tool list stays (it holds no data).
    assert_eq!(client.tool_names().len(), 6);
}

#[test]
fn a_connected_client_holds_no_store_clone() {
    let mcp = mcp(AgentMode::ReadWrite, &[INBOX_ID]);
    let baseline = mcp.store().handle_count();
    let mut client = mcp.client();
    client.handshake("Claude");
    client.call("add_entry", json!({"text": "после вызова"}));
    client.call("list_chats", json!({}));
    assert_eq!(
        mcp.store().handle_count(),
        baseline,
        "neither the listener, nor a connection, nor the call tasks hold a Store clone"
    );
}

#[test]
fn the_reconnect_marker_from_the_bridge_is_its_own_log_row_not_a_second_connect() {
    let mcp = mcp(AgentMode::Read, &[INBOX_ID]);
    let mut plain = mcp.client();
    plain.handshake("Claude");
    let mut replayed = mcp.client();
    replayed.send_raw(br#"{"jsonrpc":"2.0","method":"kinige/reconnect"}"#);
    replayed.handshake("Claude");
    assert!(!replayed.call("list_chats", json!({})).0);
    let count = |tool: &str| log_tools(&mcp).iter().filter(|(_, t, _)| t == tool).count();
    assert_eq!(
        count("connect"),
        1,
        "the repeated initialize from the bridge is not a \"connect\""
    );
    assert_eq!(
        count("reconnect"),
        1,
        "no silent paths: a reconnect is a log row"
    );
    drop((plain, replayed));
    wait_for("both connections to disconnect", || {
        count("disconnect") >= 2
    });
}

/// The marker arrives in parts (the bridge writes it with one `write`, but a socket does not promise that): it is still a "reconnect".
#[test]
fn the_reconnect_marker_arriving_in_pieces_is_still_recognised() {
    let mcp = mcp(AgentMode::Read, &[INBOX_ID]);
    let mut client = mcp.client();
    let marker = br#"{"jsonrpc":"2.0","method":"kinige/reconnect"}"#;
    // No pauses between the pieces: how the socket splits them is up to the kernel and proves nothing either way. That the
    // marker is recognised when it arrives in parts is pinned deterministically by the unit tests of `read_marker`.
    client.send_partial(&marker[..11]);
    client.send_partial(&marker[11..30]);
    client.send_raw(&marker[30..]);
    client.handshake("Piecewise");
    assert!(!client.call("list_chats", json!({})).0);
    assert!(
        log_tools(&mcp)
            .iter()
            .any(|(_, tool, _)| tool == "reconnect")
    );
    assert!(!log_tools(&mcp).iter().any(|(_, tool, _)| tool == "connect"));
}

/// A regular first message that only starts like the marker is not counted as the marker and is not lost.
#[test]
fn a_first_message_that_only_starts_like_the_marker_is_served_normally() {
    let mcp = mcp(AgentMode::Read, &[INBOX_ID]);
    let mut client = mcp.client();
    let hello = client.handshake("Normal");
    assert_eq!(hello["result"]["serverInfo"]["name"], "kinige");
    assert!(log_tools(&mcp).iter().any(|(_, tool, _)| tool == "connect"));
}

/// The built-in lifecycle of `rmcp` (`_meta.protocolVersion` in the request itself) lets `tools/call` and `tools/list` bypass
/// `initialize`, and not only for version 2026-07-28 but for 2025-11-25 too. Such a session would run without a "connect" and without
/// the client name, and `add_entry` would write data. The server itself requires `initialize`: the call is not executed, the database and the log
/// hold nothing, the session is not started.
#[test]
fn a_request_that_skips_initialize_by_inline_version_is_refused_and_leaves_no_trace() {
    let mcp = mcp(AgentMode::ReadWrite, &[INBOX_ID]);
    for version in ["2026-07-28", "2025-11-25"] {
        let mut client = mcp.client();
        let before = log_tools(&mcp).len();
        let meta = json!({
            "io.modelcontextprotocol/protocolVersion": version,
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/clientInfo": {"name": "Sneaky", "version": "1"}
        });
        let call = client.request(
            "tools/call",
            json!({"name": "add_entry", "arguments": {"text": "в обход рукопожатия"}, "_meta": meta}),
        );
        assert!(call["error"].is_object(), "{version}: {call}");
        assert!(call["result"].is_null(), "{version}: {call}");
        let list = client.request("tools/list", json!({"_meta": meta}));
        assert!(list["error"].is_object(), "{version}: {list}");
        assert_eq!(
            log_tools(&mcp).len(),
            before,
            "{version}: neither a connect nor a call in the log"
        );
        assert_eq!(
            mcp.store()
                .list_messages(INBOX_ID, None, 10, &Now::system())
                .unwrap()
                .messages
                .len(),
            0,
            "{version}: the entry was not created"
        );
        // A regular handshake works after this.
        client.handshake("Honest");
        assert!(!client.call("list_chats", json!({})).0);
        // A closed connection writes "disconnect" later: we wait so that it does not land in the count of the next round.
        drop(client);
        wait_for("the disconnect row", || {
            log_tools(&mcp)
                .last()
                .is_some_and(|row| row.1 == "disconnect")
        });
    }
}

/// If the connect row could not be written (the database is in recovery), it is written before the first call.
#[test]
fn a_connection_row_that_failed_at_initialize_is_written_before_the_first_call() {
    let mcp = mcp(AgentMode::Read, &[INBOX_ID]);
    let flag = mcp.fixture.app.state::<Recovery>().corruption_flag();
    flag.store(true, Ordering::SeqCst);
    let mut client = mcp.client();
    client.handshake("Late");
    flag.store(false, Ordering::SeqCst);
    assert!(
        log_tools(&mcp).is_empty(),
        "while the database is unavailable, there is no row"
    );
    assert!(!client.call("list_chats", json!({})).0);
    let rows = log_tools(&mcp);
    let tools: Vec<&str> = rows.iter().map(|(_, tool, _)| tool.as_str()).collect();
    assert_eq!(tools, ["connect", "list_chats"]);
    assert_eq!(rows[0].0, "Late");
}
