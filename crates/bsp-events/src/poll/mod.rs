//! Local poll APIs (`bsp_model::game::GameSource::LocalApiPoll`): official loopback APIs
//! the recorder reads itself while a game's session runs, today League of Legends' Live Client
//! Data API on `https://127.0.0.1:2999`. A poll API here is on loopback by its definition
//! (`bsp_integration::PollDef` names a port, no host); a game publisher's services past the machine
//! are allowed (rule `desktop`, Network) and are no poll API of this module.
//!
//! - **The address** is a constant of each game's integration (`bsp_integration::PollDef::port`;
//!   League: crate `game-league`, port 2999), never a setting and never a host name; the socket comes from the module `crate::loopback`,
//!   which dials `Ipv4Addr::LOCALHOST` only.
//! - **The client** (module `client`) speaks HTTP/1.1 GET over TLS with a minimal response
//!   reader of our own (module `response`, from when no HTTP crate could join the recorder): a
//!   500 ms connect and 1 s read timeout, bodies of at most 1 MiB, one kept connection.
//! - **TLS** is rustls on ring, pure Rust and no library to ship, chosen over Windows
//!   Schannel because it needs no unsafe FFI and its verifier is ours to write. The verifier
//!   (module `verify`) trusts one pinned root, the game's (`PollDef::root_pem`; League's is
//!   Riot's), and checks that the leaf is signed by it and the handshake by the leaf's key; it checks no name and no dates, as
//!   Riot's own tool does not (the reasons are in that module).
//! - **The thread** ([`PollThread`]) runs one game's rounds (`bsp_integration::GameAsk::Round`)
//!   once a second and reports what the game's code says of them and when the API comes and goes (module `thread`). Before a match loads the API
//!   refuses connections, which is quiet. Its stop returns at once and lets the round in flight
//!   end on the thread; the join comes later, when the thread has ended.
//! - **Per game:** its payload types, its round and its tracker are its code
//!   (`bsp_integration::Code::poll`), asked through `bsp_integration::GameCode`.
//!   Adding a game that serves such an API: its crate's `PollDef` and that code. No code here
//!   names a game.
//!
//! The engine wires them: [`PollThread::start`] for the poll source of each running game with a
//! sink that stamps each update with the clock and hands it to the bounded control channel. It
//! keeps one thread per game: a new one starts only after the game's stopped thread ended.

mod cert;
mod client;
mod payload;
mod response;
mod thread;
mod verify;

use std::net::TcpStream;
use std::time::Duration;

pub use client::GetError;
pub use payload::PollUpdate;
pub use thread::{POLL_EVERY, PollError, PollStats, PollThread};

// The loopback step of a match report dials through the same client (`crate::report::io`).
#[cfg(test)]
pub(crate) use client::tests::{ca, recording_server};
pub(crate) use client::{ApiClient, Timeouts};
pub(crate) use verify::PinnedRoot;

/// The body of one GET of `path` on `127.0.0.1:port` with `headers`, when the server's certificate
/// chains to `root_pem` and it answers 200: a request of the add-on host
/// (`HttpRequest::root` of the contract). Each step of the answer may take `wait`. `connected` gets
/// the socket before anything is sent: ending what waits on it (`shutdown` and `CancelIoEx`) ends the
/// request.
pub fn get_pinned(
    (port, root_pem): (u16, &str),
    path: &str,
    headers: &[(&str, &str)],
    wait: Duration,
    connected: impl FnOnce(TcpStream),
) -> Result<Vec<u8>, GetError> {
    let root = PinnedRoot::from_pem(root_pem).map_err(GetError::Tls)?;
    let client = ApiClient::new(port, root, Timeouts::waiting(wait)).map_err(GetError::Tls)?;
    client.fetch_once(path, headers, connected)
}
