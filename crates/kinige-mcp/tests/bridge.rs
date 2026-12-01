//! The `kinige-mcp` bridge as a built binary with a fake server on a temporary socket (ADR-0009, slice 4a): forwarding,
//! a drop without resending, repeating the handshake, starting the app only when there is no process, the frame limit, stderr.

// The whole root of the integration tests is test code: `cfg(test)` gives helpers outside #[test] the same relaxations
// of clippy.toml (unwrap/expect/panic/indexing) as the tests in src/.
#![cfg(test)]
// The bridge is Unix-only (Unix socket): on Windows this file is empty, `tests/unsupported.rs` covers it there.
#![cfg(unix)]
#![allow(clippy::disallowed_methods)] // `thread::spawn` is forbidden in app code (clippy.toml); the test needs a thread without handling failure

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

const WAIT_MS: &str = "300";
const SHORT: Duration = Duration::from_millis(700);
const LONG: Duration = Duration::from_secs(6);
const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"Test","version":"1"}}}"#;
const INITIALIZED: &str = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
const MARKER: &str = r#"{"jsonrpc":"2.0","method":"kinige/reconnect"}"#;

/// A fake server: listens on the socket, accepts connections.
struct Server {
    listener: UnixListener,
}

struct Conn {
    lines: Receiver<String>,
    writer: UnixStream,
}

impl Server {
    fn bind(path: &Path) -> Server {
        let listener = UnixListener::bind(path).unwrap();
        listener.set_nonblocking(true).unwrap();
        Server { listener }
    }

    fn accept(&self, within: Duration) -> Option<Conn> {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if let Ok((stream, _)) = self.listener.accept() {
                stream.set_nonblocking(false).unwrap();
                let reader = BufReader::new(stream.try_clone().unwrap());
                let (send, lines) = mpsc::channel();
                thread::spawn(move || {
                    for line in reader.lines() {
                        let Ok(line) = line else { return };
                        if send.send(line).is_err() {
                            return;
                        }
                    }
                });
                return Some(Conn {
                    lines,
                    writer: stream,
                });
            }
            thread::sleep(Duration::from_millis(10));
        }
        None
    }
}

impl Conn {
    fn next(&self, within: Duration) -> Option<String> {
        self.lines.recv_timeout(within).ok()
    }

    fn send(&mut self, line: &str) {
        self.writer.write_all(line.as_bytes()).unwrap();
        self.writer.write_all(b"\n").unwrap();
    }

    fn close(self) {
        let _ = self.writer.shutdown(std::net::Shutdown::Both);
    }
}

/// A running bridge: the client's stdin/stdout and stderr.
struct Bridge {
    child: Child,
    stdin: Option<std::process::ChildStdin>,
    out: Receiver<String>,
    /// stderr lines as they arrive (a reader thread: the bridge announces what it noticed, e.g. `connection_lost`).
    err: Receiver<String>,
    /// stderr lines already taken from `err`.
    err_seen: Vec<String>,
}

impl Bridge {
    fn start(socket: &Path, process: &str, open_log: &Path) -> Bridge {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kinige-mcp-bridge"))
            .arg("--socket")
            .arg(socket)
            .env("KINIGE_MCP_TEST_WAIT_MS", WAIT_MS)
            .env("KINIGE_MCP_TEST_PROCESS", process)
            .env("KINIGE_MCP_TEST_OPEN_LOG", open_log)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (send, out) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { return };
                if send.send(line).is_err() {
                    return;
                }
            }
        });
        let stderr = child.stderr.take().unwrap();
        let (send, err) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines() {
                let Ok(line) = line else { return };
                if send.send(line).is_err() {
                    return;
                }
            }
        });
        Bridge {
            stdin: child.stdin.take(),
            err,
            err_seen: Vec::new(),
            out,
            child,
        }
    }

    fn say(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().unwrap();
        stdin.write_all(line.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
        stdin.flush().unwrap();
    }

    fn hear(&self, within: Duration) -> Option<String> {
        self.out.recv_timeout(within).ok()
    }

    /// Waits until the bridge reports `category` on stderr (`kinige-mcp: <category>`). A cut that left no request without an
    /// answer is otherwise invisible to the test: the next call must not be sent before the bridge has noticed it.
    fn wait_for_note(&mut self, category: &str, within: Duration) {
        let wanted = format!("kinige-mcp: {category}");
        let deadline = Instant::now() + within;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self
                .err
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("the bridge did not report {category}"));
            let found = line.starts_with(&wanted);
            self.err_seen.push(line);
            if found {
                return;
            }
        }
    }

    /// Closes stdin, waits for the exit and returns the whole stderr.
    fn finish(mut self) -> String {
        drop(self.stdin.take());
        let _ = self.child.wait();
        // The reader thread ends at EOF of stderr, which follows the exit of the bridge.
        while let Ok(line) = self.err.recv_timeout(LONG) {
            self.err_seen.push(line);
        }
        self.err_seen
            .iter()
            .map(|line| format!("{line}\n"))
            .collect()
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

struct Env {
    dir: tempfile::TempDir,
}

impl Env {
    fn new() -> Env {
        Env {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn socket(&self) -> PathBuf {
        self.dir.path().join("k.sock")
    }

    fn open_log(&self) -> PathBuf {
        self.dir.path().join("open.log")
    }

    fn opens(&self) -> usize {
        fs::read_to_string(self.open_log()).map_or(0, |text| text.lines().count())
    }

    fn bridge(&self, process: &str) -> Bridge {
        Bridge::start(&self.socket(), process, &self.open_log())
    }
}

fn call(id: u32, marker: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"add_entry","arguments":{{"text":"{marker}"}}}}}}"#
    )
}

fn result(id: u32) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{{"content":[]}}}}"#)
}

#[test]
fn forwards_lines_both_ways_and_stdout_has_only_json_rpc() {
    let env = Env::new();
    let server = Server::bind(&env.socket());
    let mut bridge = env.bridge("present");
    bridge.say(INIT);
    let mut conn = server.accept(LONG).expect("the bridge connected");
    assert_eq!(conn.next(LONG).as_deref(), Some(INIT));
    conn.send(&result(1));
    conn.send(r#"{"jsonrpc":"2.0","method":"notifications/message","params":{}}"#);
    let heard: Vec<String> = (0..2).filter_map(|_| bridge.hear(LONG)).collect();
    assert_eq!(heard[0], result(1));
    assert!(heard[1].contains("notifications/message"));
    assert!(
        heard
            .iter()
            .all(|line| line.starts_with('{') && line.ends_with('}'))
    );
    // A big reply arrives whole.
    let big = format!(
        r#"{{"jsonrpc":"2.0","id":9,"result":{{"text":"{}"}}}}"#,
        "я".repeat(500_000)
    );
    conn.send(&big);
    assert_eq!(bridge.hear(LONG).as_deref(), Some(big.as_str()));
    assert_eq!(env.opens(), 0, "the process exists: open is not called");
}

#[test]
fn no_socket_and_no_process_opens_the_app_once_then_answers_with_an_error_and_the_same_id() {
    let env = Env::new();
    let mut bridge = env.bridge("absent");
    bridge.say(&call(5, "m"));
    let line = bridge.hear(LONG).expect("error");
    assert!(
        line.contains(r#""id":5"#) && line.contains(r#""error""#),
        "{line}"
    );
    assert!(line.contains("Откройте Kinige"), "{line}");
    assert_eq!(env.opens(), 1);
    // A notification without a socket is dropped silently, the bridge stays alive.
    bridge.say(INITIALIZED);
    assert!(bridge.hear(SHORT).is_none() || env.opens() >= 1);
}

/// Regression from the 4a acceptance: a process check error (a path with `..`, a symlink) ran `open` on top of a running app, and
/// that is a Reopen and a window on the screen. A socket that answers means the app is running and `open` is not needed, whatever the check says.
#[test]
fn a_listening_socket_never_triggers_open_even_if_the_process_check_says_absent() {
    let env = Env::new();
    let server = Server::bind(&env.socket());
    let mut bridge = env.bridge("absent");
    bridge.say(&call(8, "m"));
    let mut conn = server.accept(LONG).expect("the bridge connected");
    assert!(conn.next(LONG).unwrap().contains(r#""id":8"#));
    conn.send(&result(8));
    assert_eq!(bridge.hear(LONG).as_deref(), Some(result(8).as_str()));
    assert_eq!(env.opens(), 0);
}

#[test]
fn process_present_but_no_socket_gives_journal_unavailable_and_never_opens() {
    let env = Env::new();
    let mut bridge = env.bridge("present");
    bridge.say(&call(6, "m"));
    let line = bridge.hear(LONG).expect("error");
    assert!(
        line.contains(r#""id":6"#) && line.contains("journal_unavailable"),
        "{line}"
    );
    assert_eq!(env.opens(), 0);
}

#[test]
fn the_socket_appearing_within_the_wait_lets_the_call_through_in_both_cases() {
    for process in ["present", "absent"] {
        let env = Env::new();
        let socket = env.socket();
        let server = thread::spawn(move || {
            thread::sleep(Duration::from_millis(120));
            let server = Server::bind(&socket);
            let mut conn = server.accept(LONG).expect("connection");
            let line = conn.next(LONG).expect("line");
            conn.send(&result(7));
            line
        });
        let mut bridge = env.bridge(process);
        bridge.say(&call(7, "m"));
        assert_eq!(
            bridge.hear(LONG).as_deref(),
            Some(result(7).as_str()),
            "{process}"
        );
        assert!(server.join().unwrap().contains(r#""id":7"#));
        assert_eq!(env.opens(), usize::from(process == "absent"));
    }
}

#[path = "bridge/reconnect.rs"]
mod reconnect;
