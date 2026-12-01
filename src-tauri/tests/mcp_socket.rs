//! The MCP server socket (ADR-0009, slice 4a): permissions, symlinks, a foreign owner, a second instance, a long path, rebinding,
//! a `bind` and `chmod` failure, removal on exit.

// The whole root of the integration tests is test code: `cfg(test)` gives helpers outside #[test] the same relaxations
// of clippy.toml (unwrap/expect/panic/indexing) as the tests in src/.
#![cfg(test)]
// The MCP server is a Unix socket; there is none on Windows (slice 10a).
#![cfg(unix)]

mod common;

use common::mcp::*;
use common::*;
use kinige_domain::AgentMode;
use kinige_domain::groups::INBOX_ID;
use kinige_lib::mcp::{self, McpHandle, McpState, SocketError};
use kinige_store::Store;
use serde_json::json;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};
use tauri::Manager;

fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path)
        .unwrap()
        .permissions()
        .mode()
        & 0o777
}

fn error_of(fixture: &Fixture) -> Option<SocketError> {
    fixture.app.state::<McpHandle>().0.error()
}

/// Our own uid: `own_uid` builds a pair of tokio sockets and therefore requires a runtime.
fn own() -> u32 {
    tauri::async_runtime::block_on(async { mcp::own_uid().unwrap() })
}

fn plain_fixture() -> Fixture {
    let fixture = fixture();
    mcp::start(fixture.app.handle(), fixture.data.path());
    fixture
}

#[test]
fn the_socket_file_is_0600_and_its_folder_0700() {
    let mcp = mcp(AgentMode::Read, &[INBOX_ID]);
    assert_eq!(mode(&mcp.socket), 0o600);
    assert_eq!(mode(mcp.socket.parent().unwrap()), 0o700);
    assert!(error_of(&mcp.fixture).is_none());
}

#[test]
fn a_symlinked_or_loose_folder_makes_mcp_unavailable_but_the_journal_keeps_working() {
    // The socket folder is a symlink to a foreign place.
    let fixture = fixture();
    let elsewhere = tempfile::tempdir().unwrap();
    symlink(elsewhere.path(), fixture.data.path().join("mcp")).unwrap();
    mcp::start(fixture.app.handle(), fixture.data.path());
    assert_eq!(error_of(&fixture), Some(SocketError::DirUnsafe));
    assert!(
        std::fs::read_dir(elsewhere.path())
            .unwrap()
            .next()
            .is_none(),
        "nothing was put into the foreign folder"
    );
    // The journal works, the socket error is visible to the window.
    let main = window(&fixture, "settings");
    let access = call(&main, "get_agent_access", json!({})).unwrap();
    assert_eq!(access["socket"]["error"], "dir_unsafe");
    assert_eq!(access["socket"]["listening"], false);
    fixture
        .app
        .state::<Store>()
        .send_message(INBOX_ID, "запись", &kinige_store::Now::system())
        .unwrap();

    // Permissions wider than 0700 are also unsafe.
    let loose = fixture_without_start();
    let dir = loose.data.path().join("mcp");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    mcp::start(loose.app.handle(), loose.data.path());
    assert_eq!(error_of(&loose), Some(SocketError::DirUnsafe));
}

fn fixture_without_start() -> Fixture {
    fixture()
}

#[test]
fn a_responding_old_socket_means_a_second_kinige_and_its_server_is_not_started() {
    let first = plain_fixture();
    assert!(error_of(&first).is_none());
    // A second Kinige on the same data: the fixture has its own, different data directory, so we take the first one's path directly.
    let path = first.app.state::<McpHandle>().0.path().to_path_buf();
    let uid = own();
    let second = tauri::async_runtime::block_on(async { mcp::bind(&path, uid) });
    assert_eq!(second.err(), Some(SocketError::SecondInstance));
    // The first one keeps answering.
    assert!(UnixStream::connect(&path).is_ok());
}

#[test]
fn a_stale_socket_file_is_replaced_and_a_foreign_file_is_left_alone() {
    let fixture = fixture();
    let dir = fixture.data.path().join("mcp");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = dir.join("kinige.sock");
    // An old socket without a listener (the process died): it is removed, the listener comes up.
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    mcp::start(fixture.app.handle(), fixture.data.path());
    assert!(error_of(&fixture).is_none());
    assert!(UnixStream::connect(&path).is_ok());

    // A foreign regular file lies in place of the socket: we do not touch it, MCP is unavailable.
    let other = common::fixture();
    let dir = other.data.path().join("mcp");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(dir.join("kinige.sock"), "мои заметки").unwrap();
    mcp::start(other.app.handle(), other.data.path());
    assert_eq!(error_of(&other), Some(SocketError::BindFailed));
    assert_eq!(
        std::fs::read_to_string(dir.join("kinige.sock")).unwrap(),
        "мои заметки"
    );
}

#[test]
fn a_failed_chmod_after_bind_removes_the_socket_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = dir.path().join("k.sock");
    let uid = own();
    let failed = tauri::async_runtime::block_on(async {
        mcp::bind_with(&path, uid, |_| Err(std::io::Error::other("chmod refused")))
    });
    assert_eq!(failed.err(), Some(SocketError::BindFailed));
    assert!(
        !path.exists(),
        "a socket file with wrong permissions does not remain"
    );
}

#[test]
fn a_long_data_dir_falls_back_to_a_short_path_in_the_temp_dir() {
    let fixture = fixture();
    // Many nested folders and not one long name: a path component name is limited to 255 bytes (NAME_MAX on Linux).
    let long = (0..6).fold(fixture.data.path().to_path_buf(), |path, _| {
        path.join("очень-длинное-имя-папки")
    });
    std::fs::create_dir_all(&long).unwrap();
    let uid = own();
    let expected = mcp::socket_path(&long, &std::env::temp_dir(), uid);
    assert!(expected.starts_with(std::env::temp_dir().join(format!("kinige-mcp-{uid}"))));
    mcp::start(fixture.app.handle(), &long);
    assert_eq!(fixture.app.state::<McpHandle>().0.path(), expected);
    assert!(error_of(&fixture).is_none());
    assert!(UnixStream::connect(&expected).is_ok());
    mcp::shutdown(fixture.app.handle());
    let _ = std::fs::remove_dir(expected.parent().unwrap());
}

#[test]
fn a_socket_file_removed_from_outside_is_rebound_on_the_next_check() {
    let mcp = mcp_with_recheck(AgentMode::Read, &[INBOX_ID], Duration::from_millis(150));
    let state = mcp.fixture.app.state::<McpHandle>().0.clone();
    let bound = state.binds();
    assert!(UnixStream::connect(&mcp.socket).is_ok());
    std::fs::remove_file(&mcp.socket).unwrap();
    // The file appears at `bind`, before `chmod 0600`: wait for the listener to be bound and ready, not for the file.
    wait_for_binds_above(&state, bound);
    assert!(mcp.socket.exists(), "the listener rebound to the same path");
    assert_eq!(mode(&mcp.socket), 0o600);
    let mut client = mcp.client();
    client.handshake("Claude");
    assert!(!client.call("list_chats", json!({})).0);
}

/// Waits until the supervisor has bound a listener after `seen` earlier ones. Then the socket file is final (0600) and the
/// previous listener is already closed, so every later connection reaches the new listener.
fn wait_for_binds_above(state: &McpState, seen: u64) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while state.binds() <= seen {
        assert!(
            Instant::now() < deadline,
            "the listener was not bound again"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_panic_in_the_listener_is_caught_and_the_listener_comes_back() {
    let mcp = mcp_with_recheck(AgentMode::Read, &[INBOX_ID], Duration::from_millis(200));
    let state = mcp.fixture.app.state::<McpHandle>().0.clone();
    let bound = state.binds();
    state.inject_listener_panic_for_test();
    // This connection brings the listener down; it is not served itself and is closed.
    let mut doomed = common::mcp::Client::connect(&mcp.socket);
    assert!(
        doomed.recv().is_none(),
        "the connection is closed, not served"
    );
    // A connection made before the old listener is closed would be cut (EPIPE/ECONNRESET), so the client connects only
    // after the restarted listener is bound.
    wait_for_binds_above(&state, bound);
    let mut client = mcp.client();
    client.handshake("Claude");
    assert!(!client.call("list_chats", json!({})).0);
    assert_eq!(state.error(), None);
}

#[test]
fn a_failed_first_bind_is_retried_and_the_listener_appears_when_the_folder_is_fixed() {
    let fixture = fixture();
    let elsewhere = tempfile::tempdir().unwrap();
    let link = fixture.data.path().join("mcp");
    symlink(elsewhere.path(), &link).unwrap();
    mcp::start_with_recheck(
        fixture.app.handle(),
        fixture.data.path(),
        Duration::from_millis(150),
    );
    assert_eq!(error_of(&fixture), Some(SocketError::DirUnsafe));
    // The folder was fixed (the symlink removed): the next check brings the listener up and clears the error.
    std::fs::remove_file(&link).unwrap();
    let state = fixture.app.state::<McpHandle>().0.clone();
    let path = state.path().to_path_buf();
    wait_for_binds_above(&state, 0);
    assert_eq!(error_of(&fixture), None, "the error is cleared");
    assert_eq!(mode(&path), 0o600);
    assert!(UnixStream::connect(&path).is_ok());
}

#[test]
fn the_socket_is_removed_on_exit() {
    let mcp = mcp(AgentMode::Read, &[INBOX_ID]);
    assert!(mcp.socket.exists());
    mcp::shutdown(mcp.fixture.app.handle());
    assert!(!mcp.socket.exists());
}

#[test]
fn a_connection_from_another_user_is_closed_without_an_answer() {
    let mcp = mcp(AgentMode::Read, &[INBOX_ID]);
    // A substituted `peer_cred`: the server considers a different uid its own, so our own uid is "foreign" to it.
    let (ours, theirs) = tauri::async_runtime::block_on(async {
        let (a, b) = tokio::net::UnixStream::pair().unwrap();
        (a, b)
    });
    let uid = own();
    let app = mcp.fixture.app.handle().clone();
    // The client end is configured before the server task starts: the server closes its end at once, and on macOS
    // `setsockopt` (the read timeout) on a socket whose peer has already closed fails with EINVAL.
    let mut client = {
        let std_stream = ours.into_std().unwrap();
        std_stream.set_nonblocking(false).unwrap();
        std_stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        std_stream
    };
    let serving =
        tauri::async_runtime::spawn(
            async move { mcp::serve_connection(app, theirs, uid + 1).await },
        );
    use std::io::{Read, Write};
    let _ = client.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n");
    let mut buffer = [0u8; 16];
    assert_eq!(
        client.read(&mut buffer).unwrap_or(0),
        0,
        "the connection is closed, no reply"
    );
    tauri::async_runtime::block_on(serving).unwrap();
}
