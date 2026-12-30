//! One connection under `ureq`: TCP, TLS and the buffers between them ([`Dial`]).
//!
//! # Why an own one
//! `ureq`'s hands every TLS record of 16 KiB to the socket by itself, through a copy of its own
//! \[seen in `ureq` 3.5.1, `transport/io.rs`: `TransportAdapter` has no `write_vectored`\], and
//! every agent makes a TLS configuration, a certificate verifier and a store of sessions of its own.
//! Here [`ROOM`] bytes go out as one gathered write, a read takes as much from the socket as has
//! come, and all connections of the process share one configuration, so a new one to a known server
//! resumes its session.
//!
//! # Its memory
//! A buffer of [`ROOM`] for what goes out and up to two for what comes in, which begin at
//! [`SMALL`] and double each time one read fills them. All go when the connection falls idle
//! ([`Transport::is_open`], which `ureq` asks before it keeps one): a kept connection holds none.
//!
//! The buffer that goes out begins at a [`PAGE`], and a body is read right into it
//! (`ureq`'s `send_body`), so a file can be read there without the system's cache.
//!
//! # The user's limits
//! Every byte is paid for here (`crate::limit`): before it goes to the socket, and once it came.
//!
//! # Hanging up
//! Each socket is left with its agent (`ConnectionDetails::register_shutdown`), whose `shutdown`
//! ends a read or write that is blocked on it in another thread, and one that waits for the limit.

use std::fmt;
use std::io::{self, IoSlice, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection};
use rustls_platform_verifier::BuilderVerifierExt as _;
use ureq::unversioned::transport::time::Instant;
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, NextTimeout, ShutdownHandle, Transport,
};
use ureq::{Error, Timeout};

use crate::limit::{Limit, Limits};

/// What goes to the socket or comes from it at once, at most (our own; module doc).
pub const ROOM: usize = 256 << 10;
/// What a buffer for incoming bytes begins with: the head of an answer and a small body.
const SMALL: usize = 16 << 10;
/// Where the buffer that goes out begins: a file read without the system's cache wants its
/// memory at a sector's border, and no sector is larger.
pub const PAGE: usize = 4 << 10;
/// The least an address is waited for when a host has several.
const LEAST: Duration = Duration::from_millis(10);

/// Whom a connection trusts.
#[derive(Clone, Default)]
pub enum Trust {
    /// The certificates Windows trusts (`rustls-platform-verifier`).
    #[default]
    Windows,
    /// What a test's own server showed.
    #[cfg(any(test, feature = "test-support"))]
    Own(Arc<ClientConfig>),
}

impl Trust {
    /// The configuration of every connection (module doc, Why an own one).
    fn config(&self) -> Result<Arc<ClientConfig>, Error> {
        static WINDOWS: OnceLock<Arc<ClientConfig>> = OnceLock::new();
        match self {
            Self::Windows => {
                if let Some(config) = WINDOWS.get() {
                    return Ok(Arc::clone(config));
                }
                let provider = Arc::new(rustls::crypto::ring::default_provider());
                let config = ClientConfig::builder_with_provider(provider)
                    .with_safe_default_protocol_versions()?
                    .with_platform_verifier()?
                    .with_no_client_auth();
                Ok(Arc::clone(WINDOWS.get_or_init(|| Arc::new(config))))
            }
            #[cfg(any(test, feature = "test-support"))]
            Self::Own(config) => Ok(Arc::clone(config)),
        }
    }
}

/// Opens the connections of an agent (module doc).
#[derive(Clone, Default)]
pub struct Dial {
    trust: Trust,
    limits: Limits,
}

impl Dial {
    pub fn new(trust: Trust, limits: &Limits) -> Self {
        Self { trust, limits: limits.clone() }
    }
}

impl fmt::Debug for Dial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Dial").finish_non_exhaustive()
    }
}

impl Connector for Dial {
    type Out = Connection;

    fn connect(
        &self,
        details: &ConnectionDetails<'_>,
        _nothing_before: Option<()>,
    ) -> Result<Option<Connection>, Error> {
        let stream = dialled(details)?;
        stream.set_nodelay(true)?;
        let limits = self.limits.clone();
        let line = Arc::new(Line { stream, is_hung_up: AtomicBool::new(false), limits });
        let handle = Arc::downgrade(&line) as Weak<dyn ShutdownHandle>;
        (details.register_shutdown)(handle)?;
        let mut socket = Socket { line, read_wait: None, write_wait: None };
        let tls = if details.needs_tls() {
            socket.may_wait(details.timeout)?;
            let host = details.uri.host().unwrap_or_default();
            // An IPv6 address stands in brackets in an address, and without them in a certificate.
            let host = host.trim_start_matches('[').trim_end_matches(']').to_owned();
            let name = ServerName::try_from(host).map_err(|_| Error::HostNotFound)?;
            let mut tls = Box::new(ClientConnection::new(self.trust.config()?, name)?);
            // One piece of `ROOM` is encrypted whole and leaves as one write.
            tls.set_buffer_limit(Some(ROOM));
            while tls.is_handshaking() {
                tls.complete_io(&mut socket)
                    .map_err(|error| socket.failed(details.timeout, error))?;
            }
            Some(tls)
        } else {
            None
        };
        Ok(Some(Connection { socket, tls, rooms: Rooms::default(), cipher: Filled::default() }))
    }
}

/// A socket to the first address that answers. The address that is tried has two thirds of the time
/// that is left, unless it is the last.
fn dialled(details: &ConnectionDetails<'_>) -> Result<TcpStream, Error> {
    let now = || match (details.current_time)() {
        Instant::Exact(now) => Some(now),
        Instant::AlreadyHappened | Instant::NotHappening => None,
    };
    let (began, whole) = (now(), details.timeout.not_zero().map(|whole| *whole));
    let left = || {
        let passed = began.zip(now()).map_or(Duration::ZERO, |(began, now)| now - began);
        whole.map(|whole| whole.saturating_sub(passed))
    };
    let mut failed = None;
    for (at, address) in details.addrs.iter().enumerate() {
        let is_last = at + 1 == details.addrs.len();
        let share = |left: Duration| if is_last { left } else { left * 2 / 3 };
        let opened = match left() {
            Some(left) if left.is_zero() => break,
            Some(left) => TcpStream::connect_timeout(address, share(left).max(LEAST)),
            None => TcpStream::connect(address),
        };
        match opened {
            Ok(stream) => return Ok(stream),
            Err(error) => failed = Some((*address, error)),
        }
    }
    let Some((_, error)): Option<(SocketAddr, _)> = failed else {
        return Err(Error::Timeout(Timeout::Connect));
    };
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => {
            Err(Error::Timeout(Timeout::Connect))
        }
        _ => Err(Error::Io(error)),
    }
}

/// A socket with the user's limits on it (module doc).
struct Line {
    stream: TcpStream,
    is_hung_up: AtomicBool,
    limits: Limits,
}

impl Line {
    fn pay(&self, limit: &Limit, bytes: usize) -> io::Result<()> {
        let went = limit.pay(bytes, &|| self.is_hung_up.load(Ordering::Acquire));
        if went { Ok(()) } else { Err(io::ErrorKind::ConnectionAborted.into()) }
    }
}

impl ShutdownHandle for Line {
    fn shutdown(&self) {
        self.is_hung_up.store(true, Ordering::Release);
        ShutdownHandle::shutdown(&self.stream);
        self.limits.wake();
    }
}

/// The same with the waits it was told last, so it is told only new ones.
struct Socket {
    line: Arc<Line>,
    read_wait: Option<Duration>,
    write_wait: Option<Duration>,
}

impl Socket {
    /// The longest the next reads and writes may take.
    fn may_wait(&mut self, timeout: NextTimeout) -> Result<(), Error> {
        self.may_read(timeout)?;
        self.may_write(timeout)
    }

    fn may_read(&mut self, timeout: NextTimeout) -> Result<(), Error> {
        let wait = timeout.for_read().not_zero().map(|wait| *wait);
        if wait != self.read_wait {
            self.line.stream.set_read_timeout(wait)?;
            self.read_wait = wait;
        }
        Ok(())
    }

    fn may_write(&mut self, timeout: NextTimeout) -> Result<(), Error> {
        let wait = timeout.for_write().not_zero().map(|wait| *wait);
        if wait != self.write_wait {
            self.line.stream.set_write_timeout(wait)?;
            self.write_wait = wait;
        }
        Ok(())
    }

    /// What a failed read or write means to `ureq`.
    #[expect(clippy::unused_self, reason = "reads as the socket's own")]
    fn failed(&self, timeout: NextTimeout, error: io::Error) -> Error {
        match error.kind() {
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Error::Timeout(timeout.reason),
            _ => error.into(),
        }
    }

    /// Whether the server neither closed it nor said something nobody asked for.
    fn is_quiet(&self) -> bool {
        let mut byte = [0];
        let mut stream = &self.line.stream;
        let is_quiet = stream.set_nonblocking(true).is_ok()
            && matches!(stream.read(&mut byte),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock);
        is_quiet && stream.set_nonblocking(false).is_ok()
    }
}

impl Read for Socket {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let limit = &self.line.limits.down;
        let most = into.len().min(limit.at_once());
        let count = (&self.line.stream).read(into.get_mut(..most).unwrap_or_default())?;
        self.line.pay(limit, count)?;
        Ok(count)
    }
}

impl Write for Socket {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let limit = &self.line.limits.up;
        let bytes = bytes.get(..bytes.len().min(limit.at_once())).unwrap_or_default();
        self.line.pay(limit, bytes.len())?;
        (&self.line.stream).write(bytes)
    }

    fn write_vectored(&mut self, bytes: &[IoSlice<'_>]) -> io::Result<usize> {
        let (limit, mut sum) = (&self.line.limits.up, 0);
        let most = limit.at_once();
        let fits = bytes.iter().take_while(|own| {
            sum += own.len();
            sum <= most
        });
        let count = fits.count();
        // One that is more than goes at once goes in pieces.
        let whole = bytes.get(..count).filter(|whole| !whole.is_empty());
        let Some(whole) = whole else {
            return bytes.first().map_or(Ok(0), |first| self.write(first));
        };
        self.line.pay(limit, whole.iter().map(|own| own.len()).sum())?;
        (&self.line.stream).write_vectored(whole)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Bytes that came and are taken from the front (module doc, Its memory).
#[derive(Default)]
struct Filled {
    bytes: Vec<u8>,
    from: usize,
    to: usize,
}

impl Filled {
    fn there(&self) -> &[u8] {
        self.bytes.get(self.from..self.to).unwrap_or_default()
    }

    /// Room behind what is there: at least [`SMALL`], and twice what there was when the last read
    /// filled it.
    fn room(&mut self) -> &mut [u8] {
        if self.from == self.to {
            (self.from, self.to) = (0, 0);
        } else if self.from > 0 && self.to == self.bytes.len() {
            self.bytes.copy_within(self.from..self.to, 0);
            (self.from, self.to) = (0, self.to - self.from);
        }
        if self.bytes.len() - self.to < SMALL {
            self.bytes.resize((self.to + SMALL).next_power_of_two(), 0);
        }
        self.bytes.get_mut(self.to..).unwrap_or_default()
    }

    fn came(&mut self, count: usize) {
        self.to = (self.to + count).min(self.bytes.len());
        if self.to == self.bytes.len() && self.bytes.len() < ROOM {
            self.bytes.resize((self.bytes.len() * 2).min(ROOM), 0);
        }
    }

    fn take(&mut self, count: usize) {
        self.from = (self.from + count).min(self.to);
    }
}

/// The buffers `ureq` works on.
#[derive(Default)]
struct Rooms {
    /// One [`PAGE`] longer than it is used: it begins at the first page's border in it.
    out: Vec<u8>,
    plain: Filled,
    /// Whether the last look at what came took something of it (`Buffers::can_use_input`).
    moved: bool,
}

impl Rooms {
    fn out(&mut self) -> &mut [u8] {
        if self.out.is_empty() {
            self.out = vec![0; ROOM + PAGE];
        }
        let from = self.out.as_ptr().align_offset(PAGE).min(PAGE);
        self.out.get_mut(from..from + ROOM).unwrap_or_default()
    }

    fn out_and_plain(&mut self) -> (&mut [u8], &mut Filled) {
        self.out();
        let from = self.out.as_ptr().align_offset(PAGE).min(PAGE);
        (self.out.get_mut(from..from + ROOM).unwrap_or_default(), &mut self.plain)
    }
}

impl Buffers for Rooms {
    fn output(&mut self) -> &mut [u8] {
        self.out()
    }

    fn input(&self) -> &[u8] {
        self.plain.there()
    }

    fn input_append_buf(&mut self) -> &mut [u8] {
        self.plain.room()
    }

    fn input_appended(&mut self, amount: usize) {
        self.plain.came(amount);
    }

    fn input_consume(&mut self, amount: usize) {
        self.moved = amount > 0;
        self.plain.take(amount);
    }

    fn tmp_and_output(&mut self) -> (&mut [u8], &mut [u8]) {
        let (out, plain) = self.out_and_plain();
        (plain.room(), out)
    }

    fn can_use_input(&self) -> bool {
        self.moved && !self.plain.there().is_empty()
    }
}

/// A connection of an agent (module doc).
pub struct Connection {
    socket: Socket,
    tls: Option<Box<ClientConnection>>,
    rooms: Rooms,
    /// What came and is still encrypted.
    cipher: Filled,
}

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connection").field("tls", &self.tls.is_some()).finish_non_exhaustive()
    }
}

impl Connection {
    /// Encrypts the first `amount` bytes that go out and sends them.
    fn send(&mut self, amount: usize) -> io::Result<()> {
        let mut rest = self.rooms.out().get(..amount).unwrap_or_default();
        let Some(tls) = &mut self.tls else {
            return self.socket.write_all(rest);
        };
        while !rest.is_empty() {
            let taken = tls.writer().write(rest)?;
            rest = rest.get(taken..).unwrap_or_default();
            while tls.wants_write() {
                tls.write_tls(&mut self.socket)?;
            }
        }
        Ok(())
    }

    /// Reads until bytes of the server's are there; how many, 0 at the end.
    fn receive(&mut self) -> io::Result<usize> {
        let Some(tls) = &mut self.tls else {
            let count = self.socket.read(self.rooms.plain.room())?;
            self.rooms.plain.came(count);
            return Ok(count);
        };
        loop {
            match tls.reader().read(self.rooms.plain.room()) {
                Ok(count) => {
                    self.rooms.plain.came(count);
                    return Ok(count);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error),
            }
            if self.cipher.there().is_empty() {
                let count = self.socket.read(self.cipher.room())?;
                self.cipher.came(count);
            }
            // An empty read tells it that the server is gone.
            let taken = tls.read_tls(&mut self.cipher.there())?;
            self.cipher.take(taken);
            tls.process_new_packets().map_err(|error| io::Error::other(Error::Rustls(error)))?;
            while tls.wants_write() {
                tls.write_tls(&mut self.socket)?;
            }
        }
    }

    /// Whether what came after the last answer is only what TLS says by itself (new session
    /// tickets), and no close.
    fn is_settled(&mut self) -> bool {
        let Some(tls) = &mut self.tls else { return true };
        while !self.cipher.there().is_empty() {
            let Ok(taken) = tls.read_tls(&mut self.cipher.there()) else { return false };
            self.cipher.take(taken);
            let state = tls.process_new_packets();
            if taken == 0 || state.is_err() {
                return false;
            }
        }
        let nothing_left = tls.reader().read(&mut [0]);
        matches!(nothing_left, Err(error) if error.kind() == io::ErrorKind::WouldBlock)
    }
}

impl Transport for Connection {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.rooms
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), Error> {
        self.socket.may_write(timeout)?;
        self.send(amount).map_err(|error| self.socket.failed(timeout.for_write(), error))
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        self.socket.may_read(timeout)?;
        let came = self.receive();
        came.map(|count| count > 0).map_err(|error| self.socket.failed(timeout.for_read(), error))
    }

    /// Asked before the connection is kept and before it is used again; its buffers go here
    /// (module doc, Its memory).
    fn is_open(&mut self) -> bool {
        let is_open = self.is_settled() && self.socket.is_quiet();
        self.rooms = Rooms::default();
        self.cipher = Filled::default();
        is_open
    }

    fn is_tls(&self) -> bool {
        self.tls.is_some()
    }
}
