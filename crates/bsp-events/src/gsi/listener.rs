//! The GSI listener: one loopback HTTP endpoint that every push game posts its game state to
//! (rule `anticheat`, AC-04; rule `desktop`, Network).
//!
//! - Binds `127.0.0.1:<port>` only, never `0.0.0.0`, with `std::net`. A port that another program
//!   holds, or that Windows reserves (an excluded port range answers access denied), is
//!   [`GsiError::PortInUse`], which the engine shows as the `GsiPortInUse` health issue.
//! - One thread, one connection at a time: a game sends one request and waits for the answer
//!   before the next, over a keep-alive connection. Requests are read with [`super::http`] (head
//!   at most 8 KiB, body at most 1 MiB) and the body with `super::payload::read`: a payload whose
//!   `auth.token` is not ours is answered 401 and dropped, one of a game it does not serve (the
//!   push games the engine hands it, `bsp_integration::Game::gsi`) or not of its game's shape
//!   400. The sink runs on the listener thread before the answer goes out and says whether the
//!   body had that shape: it asks the game's code, which holds up nothing but this thread.
//! - Two games at once (CS2 and Dota 2 both running) take turns: each posts within its timeout
//!   (5 s in our config) and the other's new connection replaces a silent one (below), so neither
//!   holds the listener; a payload that waits the turn arrives late by the other's request.
//! - The thread waits for bytes on the open connection and for a client on the listening socket
//!   together (`WSAPoll`), because Windows does not wake a blocking `recv` when another thread
//!   shuts the socket down. So a client that connects while the open connection is silent (a game
//!   after its request timeout, or a second game) replaces it, and a connection without a byte
//!   for 60 s (our config's heartbeat is 30 s) is closed: a stuck local client cannot hold the
//!   listener.
//! - [`GsiListener::stop`] (also on drop) sets a flag and connects to its own port once, which
//!   wakes the thread whether it waits in `accept` or on the open connection: the only socket the
//!   listener ever opens, a loopback connection to itself that sends nothing, made through
//!   [`crate::loopback`]. Then it joins the thread.
//! - Counters of requests, payloads and rejections are in [`GsiListenerStats`].
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_i18n::t;
use bsp_integration::Game;

use crate::gsi::http::{self, HeadError, Method, Persistence, RequestHead, Status};
use crate::gsi::payload::{self, Body};
use crate::{loopback, platform};

/// A connection without a byte for this long is closed; a game reconnects with its next post.
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// The listener thread ends after this many failed `accept` calls in a row instead of spinning.
const MAX_ACCEPT_FAILURES: u32 = 16;

#[derive(Debug, thiserror::Error)]
pub enum GsiError {
    /// Another program holds the port, or Windows reserves it.
    #[error("{}", t!("gsi.port", port = port.to_string()))]
    PortInUse { port: u16 },
    #[error("{}", t!("gsi.listen", port = port.to_string()))]
    Listen { port: u16, source: io::Error },
    #[error("{}", t!("gsi.thread"))]
    Thread(#[source] io::Error),
}

/// Counters since the listener started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GsiListenerStats {
    pub connections: u64,
    pub requests: u64,
    /// Payloads handed to the sink.
    pub payloads: u64,
    pub wrong_token: u64,
    /// Payloads with our token from a game we do not speak (`provider.appid`).
    pub unknown_game: u64,
    /// Bodies that were not a GSI payload of their game.
    pub malformed: u64,
    /// Requests refused before their body: bad head, wrong method, missing or too large length.
    pub refused: u64,
    pub accept_failures: u64,
}

#[derive(Default)]
struct Counters {
    connections: AtomicU64,
    requests: AtomicU64,
    payloads: AtomicU64,
    wrong_token: AtomicU64,
    unknown_game: AtomicU64,
    malformed: AtomicU64,
    refused: AtomicU64,
    accept_failures: AtomicU64,
}

impl Counters {
    fn bump(counter: &AtomicU64) {
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// State the listener thread shares with its handle.
struct Shared {
    token: String,
    /// The push games whose payloads it takes.
    games: Vec<&'static Game>,
    stop: AtomicBool,
    counters: Counters,
}

/// The running listener; stops when dropped.
pub struct GsiListener {
    port: u16,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl GsiListener {
    /// Listens on `127.0.0.1:port` (0 picks a free port, for tests) and hands every body of one
    /// of `games` with our `token` to `sink`, which says whether it is a payload of that game.
    pub fn start(
        port: u16,
        token: &str,
        games: Vec<&'static Game>,
        sink: impl FnMut(&'static Game, &str) -> bool + Send + 'static,
    ) -> Result<Self, GsiError> {
        let listener =
            TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|source| {
                match source.kind() {
                    io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied => {
                        GsiError::PortInUse { port }
                    }
                    _ => GsiError::Listen { port, source },
                }
            })?;
        let port =
            listener.local_addr().map_err(|source| GsiError::Listen { port, source })?.port();
        let shared = Arc::new(Shared {
            token: token.to_owned(),
            games,
            stop: AtomicBool::new(false),
            counters: Counters::default(),
        });
        let thread_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("gsi-listener".to_owned())
            .spawn(move || accept_loop(&listener, &thread_shared, sink))
            .map_err(GsiError::Thread)?;
        Ok(Self { port, shared, thread: Some(thread) })
    }

    /// The port it listens on.
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn stats(&self) -> GsiListenerStats {
        let c = &self.shared.counters;
        let read = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        GsiListenerStats {
            connections: read(&c.connections),
            requests: read(&c.requests),
            payloads: read(&c.payloads),
            wrong_token: read(&c.wrong_token),
            unknown_game: read(&c.unknown_game),
            malformed: read(&c.malformed),
            refused: read(&c.refused),
            accept_failures: read(&c.accept_failures),
        }
    }

    /// Ends the listener thread and closes the port.
    pub fn stop(mut self) {
        self.shut_down();
    }

    fn shut_down(&mut self) {
        let Some(thread) = self.thread.take() else { return };
        self.shared.stop.store(true, Ordering::SeqCst);
        // Refused when the thread has already ended; either way it ends now.
        let _wake = loopback::connect(self.port, Some(Duration::from_secs(1)));
        // An error is a panic of the sink on the listener thread, already reported there.
        let _sink_panicked = thread.join();
    }
}

impl Drop for GsiListener {
    fn drop(&mut self) {
        self.shut_down();
    }
}

fn accept_loop(
    listener: &TcpListener,
    shared: &Shared,
    mut sink: impl FnMut(&'static Game, &str) -> bool,
) {
    let mut buf = Vec::with_capacity(16 * 1024);
    let mut failures = 0;
    for incoming in listener.incoming() {
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        let Ok(stream) = incoming else {
            Counters::bump(&shared.counters.accept_failures);
            failures += 1;
            if failures >= MAX_ACCEPT_FAILURES {
                break;
            }
            continue;
        };
        failures = 0;
        Counters::bump(&shared.counters.connections);
        Connection { stream, listener, shared }.serve(&mut buf, &mut sink);
    }
}

/// The open connection, with the listening socket and the stop flag it waits on as well.
struct Connection<'a> {
    stream: TcpStream,
    listener: &'a TcpListener,
    shared: &'a Shared,
}

impl Connection<'_> {
    /// Serves requests until the connection closes, fails, idles, gives way to a new client or
    /// the listener stops.
    fn serve(&mut self, buf: &mut Vec<u8>, sink: &mut impl FnMut(&'static Game, &str) -> bool) {
        if self.stream.set_write_timeout(Some(WRITE_TIMEOUT)).is_err() {
            return;
        }
        buf.clear();
        while !self.stopping() {
            if self.serve_request(buf, sink) == Persistence::Close {
                break;
            }
        }
    }

    /// Reads and answers one request; returns whether the connection stays open.
    fn serve_request(
        &mut self,
        buf: &mut Vec<u8>,
        sink: &mut impl FnMut(&'static Game, &str) -> bool,
    ) -> Persistence {
        let shared = self.shared;
        let counters = &shared.counters;
        let head = match self.read_head(buf) {
            Ok(Some(head)) => head,
            Ok(None) => return Persistence::Close,
            Err(error) => {
                Counters::bump(&counters.refused);
                return self.respond(Status::for_error(error), Persistence::Close);
            }
        };
        Counters::bump(&counters.requests);
        let refusal = match (head.method, head.content_length) {
            (Method::Other, _) => Some(Status::MethodNotAllowed),
            (Method::Post, None) => Some(Status::LengthRequired),
            (Method::Post, Some(len)) if len > http::MAX_BODY => Some(Status::PayloadTooLarge),
            (Method::Post, Some(_)) => None,
        };
        if let Some(status) = refusal {
            Counters::bump(&counters.refused);
            return self.respond(status, Persistence::Close);
        }
        let total = head.len + head.content_length.unwrap_or(0);
        if !self.read_body(buf, &head, total) {
            return Persistence::Close;
        }
        let status = match buf
            .get(head.len..total)
            .map(|body| payload::read(body, &shared.token, &shared.games))
        {
            Some(Body::Of(game, body)) if sink(game, body) => {
                Counters::bump(&counters.payloads);
                Status::Ok
            }
            Some(Body::WrongToken) => {
                Counters::bump(&counters.wrong_token);
                Status::Unauthorized
            }
            Some(Body::UnknownGame) => {
                Counters::bump(&counters.unknown_game);
                Status::BadRequest
            }
            Some(Body::Of(..) | Body::Malformed) | None => {
                Counters::bump(&counters.malformed);
                Status::BadRequest
            }
        };
        buf.drain(..total);
        self.respond(status, head.persistence)
    }

    /// The next request head; `None` when the connection ended before it was complete.
    fn read_head(&mut self, buf: &mut Vec<u8>) -> Result<Option<RequestHead>, HeadError> {
        loop {
            if let Some(head) = http::parse_head(buf)? {
                return Ok(Some(head));
            }
            if !self.read_more(buf) {
                return Ok(None);
            }
        }
    }

    /// Reads until `buf` holds `total` bytes; answers `Expect: 100-continue` first. False when the
    /// connection ended before.
    fn read_body(&mut self, buf: &mut Vec<u8>, head: &RequestHead, total: usize) -> bool {
        if head.expect_continue && buf.len() < total {
            let interim = Status::Continue.response(Persistence::KeepAlive);
            if self.stream.write_all(interim).is_err() {
                return false;
            }
        }
        while buf.len() < total {
            if !self.read_more(buf) {
                return false;
            }
        }
        true
    }

    /// Waits for the next bytes and appends them to `buf`. False when the connection ends: the
    /// peer closed it or it failed, it idled for [`IDLE_TIMEOUT`], the listener stops, or a new
    /// client waits while this connection is silent.
    fn read_more(&mut self, buf: &mut Vec<u8>) -> bool {
        let readable = platform::wait_readable(&self.stream, self.listener, IDLE_TIMEOUT);
        if self.stopping() || !matches!(readable, Ok(true)) {
            return false;
        }
        let mut chunk = [0_u8; 8 * 1024];
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => return false,
                Ok(n) => {
                    buf.extend_from_slice(chunk.get(..n).unwrap_or_default());
                    return true;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return false,
            }
        }
    }

    fn respond(&mut self, status: Status, persistence: Persistence) -> Persistence {
        match self.stream.write_all(status.response(persistence)) {
            Ok(()) => persistence,
            Err(_) => Persistence::Close,
        }
    }

    fn stopping(&self) -> bool {
        self.shared.stop.load(Ordering::SeqCst)
    }
}
