//! `kinige-mcp --socket <path>` -- the MCP bridge: JSON-RPC lines from stdin go to the Kinige Unix socket, replies go to stdout
//! (ADR-0009, slice 4a). It is started by an MCP client (Claude Desktop, Claude Code). The bridge does not open the database.
//!
//! Unix only. On Windows (slice 10a) there is no AI-agent access until named pipes (slice 10): the binary builds, but
//! on its first run it says so in one line and exits with code 2.

#[cfg(unix)]
mod bridge;
#[cfg(unix)]
mod frames;
#[cfg(unix)]
mod host;
mod log;
#[cfg(unix)]
mod scan;

#[cfg(unix)]
use bridge::{Bridge, Config};
#[cfg(unix)]
use host::Host;
#[cfg(unix)]
use std::path::PathBuf;
#[cfg(unix)]
use std::time::Duration;
#[cfg(unix)]
use std::{env, io};

/// How long to wait for the app socket: the app may still be starting.
#[cfg(unix)]
const WAIT: Duration = Duration::from_secs(10);
/// Override of the wait in the bridge tests (debug builds only), ms.
#[cfg(all(unix, debug_assertions))]
const TEST_WAIT_MS: &str = "KINIGE_MCP_TEST_WAIT_MS";

/// What the bridge says where it has nothing to connect to the app with.
#[cfg(not(unix))]
const UNSUPPORTED: &str = "unsupported: AI agent access is not available on this platform yet";

#[cfg(unix)]
fn main() {
    let Some(socket) = socket_argument() else {
        log::note("usage: kinige-mcp --socket <path>", None);
        std::process::exit(2);
    };
    #[cfg(debug_assertions)]
    let wait = env::var(TEST_WAIT_MS)
        .ok()
        .and_then(|text| text.parse::<u64>().ok())
        .map_or(WAIT, Duration::from_millis);
    #[cfg(not(debug_assertions))]
    let wait = WAIT;
    let bridge = Bridge::new(
        Config::new(socket, wait),
        Host::locate(),
        Box::new(io::stdout()),
    );
    bridge.run(io::stdin().lock());
}

#[cfg(not(unix))]
fn main() {
    log::note(UNSUPPORTED, None);
    std::process::exit(2);
}

#[cfg(unix)]
fn socket_argument() -> Option<PathBuf> {
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--socket" {
            return args.next().map(PathBuf::from);
        }
    }
    None
}
