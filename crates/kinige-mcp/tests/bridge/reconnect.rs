//! Reconnect, frame-limit, garbage, and stderr tests for `kinige-mcp` (split from `tests/bridge.rs`, KINIG-51).

use super::*;

#[test]
fn a_cut_with_add_entry_in_flight_answers_with_an_error_and_never_resends() {
    let env = Env::new();
    let server = Server::bind(&env.socket());
    let mut bridge = env.bridge("present");
    bridge.say(&call(3, "MARKER-ONE"));
    let mut conn = server.accept(LONG).unwrap();
    let got = conn.next(LONG).unwrap();
    assert!(got.contains("MARKER-ONE"));
    conn.send("");
    conn.close();
    let line = bridge.hear(LONG).expect("an error instead of a reply");
    assert!(
        line.contains(r#""id":3"#) && line.contains("потеряно"),
        "{line}"
    );
    // There is no resend: a new connection does not appear until the client writes itself.
    assert!(
        server.accept(SHORT).is_none(),
        "the bridge must not reconnect by itself"
    );
    // The next request goes into the new connection, and the old one does not get there.
    bridge.say(&call(4, "MARKER-TWO"));
    let mut second = server.accept(LONG).unwrap();
    assert!(second.next(LONG).unwrap().contains("MARKER-TWO"));
    assert!(second.next(SHORT).is_none(), "no repeat at all");
    second.send(&result(4));
    assert_eq!(bridge.hear(LONG).as_deref(), Some(result(4).as_str()));
}

#[test]
fn after_a_reconnect_the_handshake_is_repeated_and_its_answer_never_reaches_the_client() {
    let env = Env::new();
    let server = Server::bind(&env.socket());
    let mut bridge = env.bridge("present");
    bridge.say(INIT);
    let mut first = server.accept(LONG).unwrap();
    assert_eq!(first.next(LONG).as_deref(), Some(INIT));
    first.send(&result(1));
    assert_eq!(bridge.hear(LONG).as_deref(), Some(result(1).as_str()));
    bridge.say(INITIALIZED);
    assert_eq!(first.next(LONG).as_deref(), Some(INITIALIZED));
    bridge.say(&call(2, "in-flight"));
    assert!(first.next(LONG).unwrap().contains("in-flight"));
    first.close();
    let lost = bridge.hear(LONG).unwrap();
    assert!(
        lost.contains(r#""id":2"#) && lost.contains("потеряно"),
        "{lost}"
    );

    bridge.say(&call(3, "after"));
    let mut second = server.accept(LONG).unwrap();
    assert_eq!(second.next(LONG).as_deref(), Some(MARKER));
    assert_eq!(
        second.next(LONG).as_deref(),
        Some(INIT),
        "initialize repeated verbatim"
    );
    second.send(&result(1));
    assert_eq!(second.next(LONG).as_deref(), Some(INITIALIZED));
    assert!(second.next(LONG).unwrap().contains("after"));
    second.send(&result(3));
    // The client sees only the reply to its own call: it has no reply to the repeated initialize.
    assert_eq!(bridge.hear(LONG).as_deref(), Some(result(3).as_str()));
    assert!(bridge.hear(SHORT).is_none());
}

#[test]
fn a_cut_before_initialize_repeats_nothing() {
    let env = Env::new();
    let server = Server::bind(&env.socket());
    let mut bridge = env.bridge("present");
    bridge.say(&call(1, "early"));
    let first = server.accept(LONG).unwrap();
    first.next(LONG).unwrap();
    first.close();
    assert!(bridge.hear(LONG).unwrap().contains("потеряно"));
    bridge.say(&call(2, "again"));
    let second = server.accept(LONG).unwrap();
    let line = second.next(LONG).unwrap();
    assert!(
        line.contains("again"),
        "the first line of the new connection is the request itself: {line}"
    );
}

/// A server that accepted the connection but does not answer the repeated `initialize`: the client's call does not go out, the client gets
/// an error with its own `id` and not silence.
#[test]
fn a_server_that_never_answers_the_repeated_initialize_gives_the_call_an_error_and_receives_no_call()
 {
    let env = Env::new();
    let server = Server::bind(&env.socket());
    let mut bridge = env.bridge("present");
    bridge.say(INIT);
    let mut first = server.accept(LONG).unwrap();
    assert_eq!(first.next(LONG).as_deref(), Some(INIT));
    first.send(&result(1));
    bridge.hear(LONG).unwrap();
    bridge.say(INITIALIZED);
    assert_eq!(first.next(LONG).as_deref(), Some(INITIALIZED));
    first.close();
    // The bridge must notice the cut (its reader thread sees the end of the stream) before the next call; otherwise the
    // call goes into the closed connection and gets the "lost" error instead of a reconnect (it did on a loaded machine).
    // The bridge announces the cut on stderr, so wait for that line instead of sleeping.
    bridge.wait_for_note("connection_lost", LONG);
    bridge.say(&call(3, "never-delivered"));
    let mut second = server.accept(LONG).unwrap();
    assert_eq!(second.next(LONG).as_deref(), Some(MARKER));
    assert_eq!(second.next(LONG).as_deref(), Some(INIT));
    // There is no reply to initialize.
    let line = bridge.hear(LONG).expect("an error instead of silence");
    assert!(
        line.contains(r#""id":3"#) && line.contains("journal_unavailable"),
        "{line}"
    );
    assert!(
        second.next(SHORT).is_none(),
        "a call to a server that has not passed the handshake does not go out"
    );
    // The bridge shut down the timed-out socket instead of leaking its reader thread and FD.
    assert!(second.writer.write_all(b"\n").is_err());
}

#[test]
fn text_that_is_not_json_is_answered_with_a_parse_error_and_id_null_and_nothing_is_forwarded() {
    let env = Env::new();
    let mut bridge = env.bridge("absent");
    bridge.say("{not json");
    let line = bridge.hear(LONG).expect("parse error");
    assert!(
        line.contains(r#""id":null"#) && line.contains("-32700"),
        "{line}"
    );
    assert_eq!(env.opens(), 0, "garbage does not start the app");
    // The bridge is alive and keeps working.
    bridge.say(&call(2, "after-garbage"));
    let line = bridge.hear(LONG).expect("unavailability error");
    assert!(line.contains(r#""id":2"#), "{line}");
}

#[test]
fn a_client_answer_to_a_server_request_is_not_an_unanswered_request() {
    let env = Env::new();
    let server = Server::bind(&env.socket());
    let mut bridge = env.bridge("present");
    bridge.say(INIT);
    let mut conn = server.accept(LONG).unwrap();
    conn.next(LONG).unwrap();
    conn.send(&result(1));
    bridge.hear(LONG).unwrap();
    // The server asks the client for roots; the client replies; then a drop.
    conn.send(r#"{"jsonrpc":"2.0","id":"srv-1","method":"roots/list"}"#);
    assert!(bridge.hear(LONG).unwrap().contains("roots/list"));
    bridge.say(r#"{"jsonrpc":"2.0","id":"srv-1","result":{"roots":[]}}"#);
    assert!(conn.next(LONG).unwrap().contains("srv-1"));
    conn.close();
    assert!(
        bridge.hear(SHORT).is_none(),
        "the client reply does not get an error"
    );
}

#[test]
fn a_frame_over_4_mib_is_rejected_on_both_sides() {
    let env = Env::new();
    let server = Server::bind(&env.socket());
    let mut bridge = env.bridge("present");
    bridge.say(INIT);
    let mut conn = server.accept(LONG).unwrap();
    conn.next(LONG).unwrap();
    conn.send(&result(1));
    bridge.hear(LONG).unwrap();
    // From the client: an error with the real id (it stands before the cut), nothing goes to the server, the bridge is alive.
    let huge = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"x","params":"{}"}}"#,
        "z".repeat(4 * 1024 * 1024 + 10)
    );
    bridge.say(&huge);
    let line = bridge.hear(LONG).expect("error");
    assert!(
        line.contains(r#""id":2"#) && line.contains("4 MiB"),
        "{line}"
    );
    // An id after a long value cannot be taken from the saved beginning: then null.
    let late_id = format!(
        r#"{{"jsonrpc":"2.0","method":"x","params":"{}","id":9}}"#,
        "z".repeat(4 * 1024 * 1024 + 10)
    );
    bridge.say(&late_id);
    let line = bridge.hear(LONG).expect("error");
    assert!(
        line.contains(r#""id":null"#) && line.contains("4 MiB"),
        "{line}"
    );
    bridge.say(&call(3, "ok"));
    assert!(
        conn.next(LONG).unwrap().contains(r#""id":3"#),
        "only the next request went to the server"
    );
    // From the server: the connection is closed, the unanswered request gets an error.
    let huge_reply = format!(
        r#"{{"jsonrpc":"2.0","id":3,"result":"{}"}}"#,
        "z".repeat(4 * 1024 * 1024 + 10)
    );
    let _ = conn.writer.write_all(huge_reply.as_bytes());
    let _ = conn.writer.write_all(b"\n");
    let line = bridge.hear(LONG).expect("an error instead of a huge reply");
    assert!(
        line.contains(r#""id":3"#) && line.contains("потеряно"),
        "{}",
        line.chars().take(200).collect::<String>()
    );
}

#[test]
fn stderr_holds_only_categories_and_never_contents() {
    let env = Env::new();
    let server = Server::bind(&env.socket());
    let mut bridge = env.bridge("present");
    bridge.say(&call(1, "СЕКРЕТНЫЙ-МАРКЕР-9917"));
    let conn = server.accept(LONG).unwrap();
    assert!(conn.next(LONG).unwrap().contains("СЕКРЕТНЫЙ"));
    conn.close();
    bridge.hear(LONG).unwrap();
    bridge.say(r#"{"jsonrpc":"2.0","id":"СЕКРЕТНЫЙ-ID-9917\n\u001b[31m","method":"tools/call","params":{"arguments":{"text":"СЕКРЕТНЫЙ-МАРКЕР-9917"}}}"#);
    server.accept(LONG).unwrap().close();
    bridge.hear(LONG).unwrap();
    let stderr = bridge.finish();
    assert!(
        stderr.lines().all(|line| line.starts_with("kinige-mcp: ")),
        "{stderr}"
    );
    assert!(
        !stderr.contains("МАРКЕР") && !stderr.contains("СЕКРЕТНЫЙ-ID"),
        "{stderr}"
    );
}

#[test]
fn without_socket_argument_the_bridge_exits_with_usage() {
    let output = Command::new(env!("CARGO_BIN_EXE_kinige-mcp-bridge"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}
