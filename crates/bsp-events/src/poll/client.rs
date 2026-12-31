//! The poll client: GET requests over TLS to one loopback port, over one keep-alive connection
//! reused from request to request (module `poll`, The client).
//!
//! - **Connection.** [`crate::loopback::connect`] with a 500 ms connect timeout, then rustls with
//!   the API's [`PinnedRoot`] as its only verifier, TLS 1.2 or 1.3. Reads and writes time out
//!   after 1 s (our own numbers: the API is on the same machine and answers in milliseconds
//!   when it answers at all). Both are the caller's [`Timeouts`]; the tests have none, so a
//!   request of theirs ends on the server's bytes or its close. A connection that fails, closes or
//!   answers `Connection: close` is dropped and the next request connects again, so a game that
//!   restarted its server is found on the next poll.
//! - **A stale connection.** A kept connection the server closed while it idled fails before
//!   the response's first byte; the request is sent once more on a new connection.
//! - **Errors** ([`GetError`]): nothing listens or the connection ended is `Unreachable`, a timeout
//!   that ran out is `Late`, both the quiet state before a match loads; a status other than 200 is `Status`;
//!   a certificate that is not the root's or a failed handshake is `Tls`; a response that breaks
//!   the reader's framing or caps (module `response`) is `Malformed`. A game's round sees the
//!   first three as `RoundError::NotAnswering` and the others as `RoundError::Failed`
//!   (`bsp_integration::LoopbackGet`).
//! - **More headers** ([`ApiClient::fetch_with`]): a GET may carry request headers of the caller's,
//!   such as the credential a match report's loopback step sends (`crate::report`). One that is
//!   not plain ASCII on one line is refused; the request text is cleared after the exchange, so
//!   the client keeps no credential between two requests.
#![warn(clippy::indexing_slicing)]

use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use bsp_i18n::t;
use bsp_integration::{LoopbackGet, RoundError};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};

use crate::loopback;
use crate::poll::response::{self, ResponseError};
use crate::poll::verify::PinnedRoot;

/// How long a client waits for its API (module doc, Connection); `None` waits without a bound.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timeouts {
    connect: Option<Duration>,
    io: Option<Duration>,
}

impl Timeouts {
    pub(crate) const LOOPBACK: Self =
        Self { connect: Some(Duration::from_millis(500)), io: Some(Duration::from_secs(1)) };

    /// For a program that may take `wait` for each step of its answer.
    pub(crate) const fn waiting(wait: Duration) -> Self {
        Self { io: Some(wait), ..Self::LOOPBACK }
    }

    #[cfg(test)]
    pub(crate) const NONE: Self = Self { connect: None, io: None };
}

const READ_CHUNK: usize = 16 * 1024;
/// The most one response may fill the buffer with: a full head, and a full body with the chunk
/// framing around it.
const MAX_RESPONSE: usize = response::MAX_HEAD + 2 * response::MAX_BODY;

/// Why a GET returned no body (module doc, Errors).
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum GetError {
    #[error("{}", t!("poll.silent"))]
    Unreachable,
    #[error("{}", t!("poll.silent"))]
    Late,
    #[error("{}", t!("poll.status", status = .0.to_string()))]
    Status(u16),
    #[error("{}", t!("poll.tls", error = .0.to_string()))]
    Tls(rustls::Error),
    #[error("{}", t!("poll.malformed"))]
    Malformed,
}

/// How one exchange on one connection ended.
enum Failure {
    /// The connection ended before the response's first byte.
    Silent,
    Failed(GetError),
}

impl From<Failure> for GetError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Silent => Self::Unreachable,
            Failure::Failed(error) => error,
        }
    }
}

type TlsStream = StreamOwned<ClientConnection, TcpStream>;

/// The client of one loopback API (module doc).
pub(crate) struct ApiClient {
    port: u16,
    timeouts: Timeouts,
    config: Arc<ClientConfig>,
    stream: Option<TlsStream>,
    request: String,
    buf: Vec<u8>,
    body: Vec<u8>,
}

impl ApiClient {
    /// A client of `127.0.0.1:port` that trusts `root` only.
    pub(crate) fn new(
        port: u16,
        root: PinnedRoot,
        timeouts: Timeouts,
    ) -> Result<Self, rustls::Error> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .dangerous()
            .with_custom_certificate_verifier(root.into_verifier())
            .with_no_client_auth();
        Ok(Self {
            port,
            timeouts,
            config: Arc::new(config),
            stream: None,
            request: String::new(),
            buf: Vec::with_capacity(READ_CHUNK),
            body: Vec::new(),
        })
    }

    /// GETs `path` (module doc); the body of a 200 response.
    pub(crate) fn fetch(&mut self, path: &str) -> Result<&[u8], GetError> {
        self.fetch_with(path, &[])
    }

    /// [`ApiClient::fetch`] with the request headers `headers`, each a name and its value (module
    /// doc, More headers).
    pub(crate) fn fetch_with(
        &mut self,
        path: &str,
        headers: &[(&str, &str)],
    ) -> Result<&[u8], GetError> {
        let reused = self.stream.is_some();
        let mut outcome = self.exchange(path, headers);
        if reused && matches!(outcome, Err(Failure::Silent)) {
            outcome = self.exchange(path, headers);
        }
        outcome?;
        Ok(&self.body)
    }

    /// One [`ApiClient::fetch_with`] on a connection of its own. `connected` gets its socket before
    /// anything is sent; whoever ends what waits on that (`shutdown` and `CancelIoEx`) ends the request,
    /// which is not sent again.
    pub(crate) fn fetch_once(
        mut self,
        path: &str,
        headers: &[(&str, &str)],
        connected: impl FnOnce(TcpStream),
    ) -> Result<Vec<u8>, GetError> {
        let stream = self.connect()?;
        connected(stream.sock.try_clone().map_err(|_| GetError::Unreachable)?);
        self.stream = Some(stream);
        self.exchange(path, headers)?;
        Ok(self.body)
    }

    /// Drops the connection; the next request connects again.
    pub(crate) fn disconnect(&mut self) {
        self.stream = None;
    }

    /// One request and its response of status 200 into `body`, on the kept connection or a new
    /// one. The connection stays only when the response leaves it open.
    fn exchange(&mut self, path: &str, headers: &[(&str, &str)]) -> Result<(), Failure> {
        // A line break would begin a header, or a request, of the value's own.
        let is_one_line = |own: &str| own.bytes().all(|c| c.is_ascii_graphic() || c == b' ');
        let is_whole = headers.iter().all(|(name, value)| is_one_line(name) && is_one_line(value));
        if !is_whole || !is_one_line(path) {
            return Err(Failure::Failed(GetError::Malformed));
        }
        self.request.clear();
        self.request.push_str("GET ");
        self.request.push_str(path);
        self.request.push_str(" HTTP/1.1\r\nHost: 127.0.0.1:");
        self.request.push_str(&self.port.to_string());
        self.request.push_str("\r\nAccept: application/json\r\n");
        for (name, value) in headers {
            self.request.push_str(name);
            self.request.push_str(": ");
            self.request.push_str(value);
            self.request.push_str("\r\n");
        }
        self.request.push_str("\r\n");
        let mut stream = match self.stream.take() {
            Some(stream) => stream,
            None => self.connect()?,
        };
        let result =
            read_response(&mut stream, self.request.as_bytes(), &mut self.buf, &mut self.body);
        self.request.clear();
        let (status, stays) = result?;
        if stays {
            self.stream = Some(stream);
        }
        if status == 200 { Ok(()) } else { Err(Failure::Failed(GetError::Status(status))) }
    }

    fn connect(&self) -> Result<TlsStream, Failure> {
        let socket =
            loopback::connect(self.port, self.timeouts.connect).map_err(|_| Failure::Silent)?;
        let timeouts = socket
            .set_read_timeout(self.timeouts.io)
            .and_then(|()| socket.set_write_timeout(self.timeouts.io))
            .and_then(|()| socket.set_nodelay(true));
        timeouts.map_err(|_| Failure::Silent)?;
        let name = ServerName::from(IpAddr::V4(Ipv4Addr::LOCALHOST));
        let tls = ClientConnection::new(Arc::clone(&self.config), name)
            .map_err(|error| Failure::Failed(GetError::Tls(error)))?;
        Ok(StreamOwned::new(tls, socket))
    }
}

/// The client as a game's round sees it (module doc, Errors).
impl LoopbackGet for ApiClient {
    fn get(&mut self, path: &str) -> Result<&[u8], RoundError> {
        self.fetch(path).map_err(|error| match error {
            GetError::Unreachable | GetError::Late | GetError::Status(_) => {
                RoundError::NotAnswering
            }
            GetError::Tls(_) | GetError::Malformed => RoundError::Failed(error.to_string()),
        })
    }
}

/// Writes `request` and reads its response; the status and whether the connection stays open.
fn read_response(
    stream: &mut TlsStream,
    request: &[u8],
    buf: &mut Vec<u8>,
    body: &mut Vec<u8>,
) -> Result<(u16, bool), Failure> {
    stream.write_all(request).and_then(|()| stream.flush()).map_err(|error| failure(&error))?;
    buf.clear();
    let mut chunk = [0_u8; READ_CHUNK];
    let (mut closed, mut is_late) = (false, false);
    loop {
        if let Some(head) = response::parse_head(buf).map_err(malformed)?
            && let Some(used) = response::body(buf, &head, closed, body).map_err(malformed)?
        {
            return Ok((head.status, head.keep_alive && used == buf.len()));
        }
        if is_late {
            return Err(Failure::Failed(GetError::Late));
        }
        if closed {
            // Cut off mid-response: the server went away, as quiet as no answer at all.
            return Err(if buf.is_empty() {
                Failure::Silent
            } else {
                Failure::Failed(GetError::Unreachable)
            });
        }
        if buf.len() > MAX_RESPONSE {
            return Err(Failure::Failed(GetError::Malformed));
        }
        match stream.read(&mut chunk) {
            Ok(0) => closed = true,
            Ok(n) => buf.extend_from_slice(chunk.get(..n).unwrap_or_default()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => match failure(&error) {
                Failure::Silent => closed = true,
                // A body without a length may be whole by now.
                Failure::Failed(GetError::Late) => (closed, is_late) = (true, true),
                tls @ Failure::Failed(_) => return Err(tls),
            },
        }
    }
}

/// A TLS error inside an I/O error is `Tls`, and a timeout `Late`; every other I/O error means the
/// API is not there.
fn failure(error: &io::Error) -> Failure {
    match error.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
        Some(tls) => Failure::Failed(GetError::Tls(tls.clone())),
        None if matches!(error.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
            Failure::Failed(GetError::Late)
        }
        None => Failure::Silent,
    }
}

fn malformed(_: ResponseError) -> Failure {
    Failure::Failed(GetError::Malformed)
}

#[cfg(test)]
#[path = "client_tests.rs"]
pub(super) mod tests;
