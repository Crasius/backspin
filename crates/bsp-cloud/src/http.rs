//! The one HTTP client setup every target and add-on of the workspace shares (rule `desktop`,
//! Network): how a `ureq` agent is configured, and how a failure before any
//! answer reads in our own words.
//!
//! # What an agent may do
//! - It follows no redirect and uses no proxy, not even one from the environment: a request
//!   reaches the host it was built for or nobody. A redirect is an answer like any other.
//! - `https` only, unless the caller dials a loopback test server; certificates are checked by
//!   Windows (`rustls-platform-verifier`), with ring as the crypto provider.
//! - A status is never an error of the client: the answer comes back whole, and the caller
//!   sorts it.
//!
//! # Timeouts (our own)
//! Resolving a name [`RESOLVE`], connecting with the TLS handshake [`CONNECT`], sending the
//! request's head [`SEND_HEAD`], the wait for the answer's head [`ANSWER`], and every single
//! socket read and write [`PER_IO`]. No bound on a whole body: a part sent at 1 Mbit/s takes
//! over two minutes, and a paced body waits in its reader, not in a socket. [`PER_IO`] is the
//! stall guard of a body: a part whose bytes stop moving fails within it, whatever its size,
//! and a part whose answer never comes fails after [`ANSWER`]. [`Timeouts::PRODUCT`] holds
//! them.
//!
//! # Hanging up
//! A [`Line`] is an agent that can be hung up: [`Line::hang_up`] shuts it down, which closes its
//! connections and fails a call blocked on one in another thread at once \[docs:
//! `ureq::Agent::shutdown`\], and puts a new agent in its place for the calls after.
//!
//! # Kept connections
//! An agent keeps [`KEPT`] connections a host open for [`KEPT_FOR`] after their last request.
//! A stream reads on several at once, and a seek after a pause must not wait for a handshake.
//!
//! # IPv4 first
//! `ureq` tries a host's addresses one after another, not side by side (no Happy Eyeballs), and an
//! address that does not answer keeps the next one waiting for its share of [`CONNECT`]. So an
//! address family whose route hangs costs every new connection that budget, though the other family
//! would answer at once \[measured: on a network whose IPv6 route hung, each new connection waited
//! 10.0 to 10.1 s while IPv4 answered in milliseconds; an open took 80 s, 1.1 s with IPv4 first\].
//! Every agent's resolver ([`Ipv4First`]) therefore puts a host's IPv4 addresses first, in the
//! system's order; IPv6 is still tried after them, so a network without IPv4 connects as before.
//!
//! # No secret in an error
//! `ureq`'s own error texts can hold the request's URL, which may carry a signature or a
//! session. So [`transport_error`] builds the text from the error's kind alone.

use std::io::{ErrorKind, Read};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bsp_i18n::{Kept, kept, text};
use bsp_model::time::TimeSpan;
use ureq::config::Config;
use ureq::http::Uri;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, Body};

use crate::pace::is_stopped;
use crate::target::{Problem, TargetError};

/// Resolving a name (module doc, Timeouts).
pub const RESOLVE: Duration = Duration::from_secs(10);
/// Connecting with the TLS handshake.
pub const CONNECT: Duration = Duration::from_secs(15);
/// Sending the request's head.
pub const SEND_HEAD: Duration = Duration::from_secs(30);
/// The wait for the answer's head.
pub const ANSWER: Duration = Duration::from_secs(120);
/// Every single socket read and write.
pub const PER_IO: Duration = Duration::from_secs(30);
/// Connections an agent keeps open between requests (our own): a stream's fetch lanes
/// (`crate::source::LANES`) each keep theirs, so a seek opens none. `ureq` keeps three a host
/// unless told \[docs: `ConfigBuilder::max_idle_connections_per_host`\].
pub const KEPT: usize = 16;
/// How long a connection without a request is kept (our own): a clip paused for a minute
/// seeks on without a new handshake.
pub const KEPT_FOR: Duration = Duration::from_secs(90);
/// Bytes of a text or error answer that are read at most (our own; a page of 1000 parts is
/// below 300 KiB).
pub const MAX_TEXT: u64 = 4 << 20;

/// The bounds of an agent's calls (module doc, Timeouts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeouts {
    pub resolve: Duration,
    pub connect: Duration,
    pub send_head: Duration,
    pub answer: Duration,
    pub per_io: Duration,
}

impl Timeouts {
    /// The product's bounds: [`RESOLVE`], [`CONNECT`], [`SEND_HEAD`], [`ANSWER`], [`PER_IO`].
    pub const PRODUCT: Self = Self {
        resolve: RESOLVE,
        connect: CONNECT,
        send_head: SEND_HEAD,
        answer: ANSWER,
        per_io: PER_IO,
    };
}

/// An agent as the module doc says, `https` only unless `https_only` is false, on the
/// [`Ipv4First`] resolver, with the product's [`Timeouts`].
pub fn agent(https_only: bool) -> Agent {
    agent_bounded(https_only, Timeouts::PRODUCT)
}

/// [`agent`] with the bounds `timeouts`.
pub fn agent_bounded(https_only: bool, timeouts: Timeouts) -> Agent {
    Agent::with_parts(
        config(https_only, timeouts),
        DefaultConnector::default(),
        Ipv4First(DefaultResolver::default()),
    )
}

/// An agent whose calls another thread can end (module doc, Hanging up).
#[derive(Debug)]
pub struct Line {
    agent: Mutex<Agent>,
    https_only: bool,
    timeouts: Timeouts,
}

impl Line {
    pub fn new(https_only: bool, timeouts: Timeouts) -> Self {
        Self { agent: Mutex::new(agent_bounded(https_only, timeouts)), https_only, timeouts }
    }

    /// The line whose first calls go through `agent`, until it is hung up.
    #[cfg(test)]
    pub(crate) fn over(agent: Agent) -> Self {
        Self { agent: Mutex::new(agent), https_only: false, timeouts: Timeouts::PRODUCT }
    }

    /// The agent for a call that starts now.
    pub fn agent(&self) -> Agent {
        self.agent.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Closes every connection and fails the calls in flight (module doc, Hanging up).
    pub fn hang_up(&self) {
        let fresh = agent_bounded(self.https_only, self.timeouts);
        let old = {
            let mut agent = self.agent.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut *agent, fresh)
        };
        old.shutdown();
    }
}

/// The system's resolver, a host's IPv4 addresses first (module doc, IPv4 first).
#[derive(Debug, Default)]
pub struct Ipv4First<R = DefaultResolver>(R);

impl<R: Resolver> Resolver for Ipv4First<R> {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut addresses = self.0.resolve(uri, config, timeout)?;
        // A stable sort: each family keeps the system's order.
        addresses.sort_by_key(SocketAddr::is_ipv6);
        Ok(addresses)
    }
}

/// The configuration of [`agent_bounded`].
pub fn config(https_only: bool, timeouts: Timeouts) -> Config {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    Agent::config_builder()
        .http_status_as_error(false)
        .https_only(https_only)
        .proxy(None)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent("Backspin")
        .tls_config(tls)
        .timeout_resolve(Some(timeouts.resolve))
        .timeout_connect(Some(timeouts.connect))
        .timeout_send_request(Some(timeouts.send_head))
        .timeout_recv_response(Some(timeouts.answer))
        .timeout_per_read(Some(timeouts.per_io))
        .timeout_per_write(Some(timeouts.per_io))
        .max_idle_connections(KEPT)
        .max_idle_connections_per_host(KEPT)
        .max_idle_age(KEPT_FOR)
        .build()
}

/// The body as text, at most [`MAX_TEXT`] bytes; `None` when it broke off.
pub fn read_text(body: &mut Body) -> Option<String> {
    body.with_config().limit(MAX_TEXT).lossy_utf8(true).read_to_string().ok()
}

/// Fills `into` from `body`; how many bytes came. `what` names the call.
pub fn read_into(what: impl Into<Kept>, body: Body, into: &mut [u8]) -> Result<usize, TargetError> {
    let mut reader = body.into_reader();
    let mut filled = 0;
    while let Some(rest) = into.get_mut(filled..).filter(|rest| !rest.is_empty()) {
        match reader.read(rest) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) => return Err(io_error(what, &error)),
        }
    }
    Ok(filled)
}

/// The wait a `Retry-After` header asks for, when it counts seconds.
pub fn retry_after(header: Option<&str>) -> Option<TimeSpan> {
    let seconds = header?.trim().parse::<u32>().ok()?;
    Some(TimeSpan::from_secs(i64::from(seconds)))
}

/// A failure before any answer, in our own words (module doc, No secret in an error). `what`
/// names the call ("Sending a part").
pub fn transport_error(what: impl Into<Kept>, error: &ureq::Error) -> TargetError {
    let why = match error {
        ureq::Error::Io(error) => return io_error(what, error),
        ureq::Error::Timeout(phase) => kept!("why.timeout", phase = phase.to_string()),
        ureq::Error::HostNotFound => kept!("why.no_name"),
        ureq::Error::ConnectionFailed => kept!("why.no_connection"),
        ureq::Error::Rustls(error) => kept!("why.tls", error = error.to_string()),
        ureq::Error::Tls(reason) => kept!("why.tls", error = *reason),
        ureq::Error::Protocol(_) | ureq::Error::BodyStalled => kept!("why.not_http"),
        ureq::Error::RequireHttpsOnly(_) | ureq::Error::BadUri(_) | ureq::Error::Http(_) => {
            return TargetError::of_call(Problem::BadSetup, what, text!("why.no_call"));
        }
        _ => kept!("why.request_failed"),
    };
    TargetError::of_call(Problem::Unreachable, what, why)
}

/// A failed read or write of a body: a stop the transfer was told, or a broken line.
pub fn io_error(what: impl Into<Kept>, error: &std::io::Error) -> TargetError {
    if is_stopped(error) {
        return TargetError::stopped(what);
    }
    TargetError::of_call(Problem::Unreachable, what, broken_line(error.kind()))
}

/// How a line breaks, in the words of the standard library; a kind a line does not break with
/// stays as the library names it.
fn broken_line(kind: ErrorKind) -> Kept {
    match kind {
        ErrorKind::TimedOut => kept!("line.timed_out"),
        ErrorKind::ConnectionRefused => kept!("line.refused"),
        ErrorKind::ConnectionReset => kept!("line.reset"),
        ErrorKind::ConnectionAborted => kept!("line.aborted"),
        ErrorKind::NotConnected => kept!("line.not_connected"),
        ErrorKind::HostUnreachable => kept!("line.host_unreachable"),
        ErrorKind::NetworkUnreachable => kept!("line.network_unreachable"),
        ErrorKind::NetworkDown => kept!("line.network_down"),
        ErrorKind::BrokenPipe => kept!("line.broken_pipe"),
        ErrorKind::UnexpectedEof => kept!("line.ended"),
        other => other.to_string().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers with fixed addresses, IPv6 and IPv4 mixed, as a dual-stack host's lookup can.
    #[derive(Debug)]
    struct Fixed(Vec<SocketAddr>);

    impl Resolver for Fixed {
        fn resolve(
            &self,
            _uri: &Uri,
            _config: &Config,
            _timeout: NextTimeout,
        ) -> Result<ResolvedSocketAddrs, ureq::Error> {
            let mut addresses = self.empty();
            for address in &self.0 {
                addresses.push(*address);
            }
            Ok(addresses)
        }
    }

    fn addr(text: &str) -> SocketAddr {
        text.parse().unwrap()
    }

    /// What [`Ipv4First`] makes of the system's answer `system`.
    fn first_v4(system: Vec<SocketAddr>) -> Vec<SocketAddr> {
        let uri: Uri = "https://example.invalid/".parse().unwrap();
        let config = config(true, Timeouts::PRODUCT);
        let answer = Ipv4First(Fixed(system)).resolve(&uri, &config, NextTimeout::default());
        answer.unwrap().to_vec()
    }

    /// The kinds with a message of ours say in English what the standard library says.
    #[test]
    fn a_broken_line_reads_as_the_standard_library_names_it() {
        for kind in [
            ErrorKind::TimedOut,
            ErrorKind::ConnectionRefused,
            ErrorKind::ConnectionReset,
            ErrorKind::ConnectionAborted,
            ErrorKind::NotConnected,
            ErrorKind::HostUnreachable,
            ErrorKind::NetworkUnreachable,
            ErrorKind::NetworkDown,
            ErrorKind::BrokenPipe,
            ErrorKind::UnexpectedEof,
            ErrorKind::PermissionDenied,
        ] {
            assert_eq!(broken_line(kind).source(), kind.to_string());
        }
    }

    #[test]
    fn ipv4_addresses_come_first_and_each_family_keeps_the_systems_order() {
        let system = vec![
            addr("[2001:db8::1]:443"),
            addr("192.0.2.1:443"),
            addr("[2001:db8::2]:443"),
            addr("192.0.2.2:443"),
        ];
        assert_eq!(
            first_v4(system),
            [
                addr("192.0.2.1:443"),
                addr("192.0.2.2:443"),
                addr("[2001:db8::1]:443"),
                addr("[2001:db8::2]:443"),
            ]
        );
    }
}
