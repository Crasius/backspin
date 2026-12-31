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
//! over two minutes, and one that waits for the user's limit does not wait in the socket. [`PER_IO`] is the
//! stall guard of a body: a part whose bytes stop moving fails within it, whatever its size,
//! and a part whose answer never comes fails after [`ANSWER`]. [`Timeouts::PRODUCT`] holds
//! them.
//!
//! # Connections
//! A place keeps its connections open between calls and jobs ([`Lines`]), each up to [`KEPT_FOR`]
//! after its last request: a seek after a pause and the next clip wait for no handshake. A job's
//! calls are hung up alone ([`Calls::hang_up`]). How a connection moves its bytes says
//! [`connection`].
//!
//! An answer has to be read to its end, or its connection serves nobody any more: `ureq` keeps it
//! only then \[seen in `ureq` 3.5.1, `run.rs`: `BodyHandler::do_read`\]. [`read_into`] therefore
//! asks once more behind the bytes it wants.
//!
//! # An answer proves itself
//! The bytes of an answer go into a clip, so an answer to a read says itself what it holds, or nothing of it
//! is handed on:
//! - It is a `206` that names the place that was asked for, or it is the whole object: a `200` to a read from
//!   the first byte on, as long as the object is known to be. A service, or a proxy before it, may answer
//!   `200` with the text of an error in the place of the video, and that would become the first bytes of the
//!   clip.
//! - It names the `ETag` of the object, where that is known.
//!
//! What names another `ETag` is another object ([`Problem::Replaced`]). What proves nothing is a fault of
//! the storage, which may pass ([`Problem::Busy`]).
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
//! # Where a request may end
//! A name says nothing about where it leads, and add-ons name the hosts here. So every agent looks
//! at the addresses a name has when it is dialled (`may_be_dialled`): never one that is valid on
//! this cable alone (link-local, where a cloud keeps the keys of its machines), and over plain `http`
//! only one at home ([`is_at_home`]).
//!
//! # No secret in an error
//! `ureq`'s own error texts can hold the request's URL, which may carry a signature or a
//! session. So [`transport_error`] builds the text from the error's kind alone.

pub mod connection;
mod lines;

use std::io::{ErrorKind, Read};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use bsp_i18n::{Kept, kept, text};
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;
use ureq::config::Config;
use ureq::http::{HeaderMap, StatusCode, Uri};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{Connector, NextTimeout};
use ureq::{Agent, Body, BodyReader};

use self::connection::{Dial, Trust};
pub use self::lines::{Calls, Line, Lines};
use crate::limit::Limits;
use crate::pace::is_stopped;
pub use crate::platform::hang_up;
use crate::target::{ByteRange, Problem, RemoteRef, Sink, TargetError};
use crate::verify::bare_etag;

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

/// An agent as the module doc says, `https` only unless `https_only` is false, with one connection
/// that is held to `limits`.
pub fn agent(https_only: bool, timeouts: Timeouts, limits: &Limits) -> Agent {
    agent_over(Dial::new(Trust::Windows, limits), https_only, timeouts)
}

/// The same over the connections `dial` opens.
pub fn agent_over(dial: impl Connector, https_only: bool, timeouts: Timeouts) -> Agent {
    let resolver = Guarded(Ipv4First(DefaultResolver::default()));
    Agent::with_parts(config(https_only, timeouts), dial, resolver)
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

/// Whether an address is one of the home network or this PC itself.
pub fn is_at_home(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(own) => own.is_private() || own.is_loopback(),
        IpAddr::V6(own) => own.is_unique_local() || own.is_loopback(),
    }
}

/// Whether a request may go there, `is_plain` over `http` (module doc).
fn may_be_dialled(address: IpAddr, is_plain: bool) -> bool {
    let address = address.to_canonical();
    let is_near = match address {
        IpAddr::V4(own) => own.is_link_local() || own.is_broadcast(),
        IpAddr::V6(own) => own.is_unicast_link_local(),
    };
    !is_near
        && !address.is_unspecified()
        && !address.is_multicast()
        && (!is_plain || is_at_home(address))
}

/// What a request says whose host has no address it may go to, inside `ureq::Error::Other`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the host has no address an add-on may reach")]
pub struct Shut;

/// The addresses of a host an add-on may reach (module doc).
#[derive(Debug)]
struct Guarded<R>(R);

impl<R: Resolver> Resolver for Guarded<R> {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let is_plain = uri.scheme_str() != Some("https");
        let mut open = self.empty();
        for address in &self.0.resolve(uri, config, timeout)? {
            if may_be_dialled(address.ip(), is_plain) {
                open.push(*address);
            }
        }
        if open.is_empty() {
            return Err(ureq::Error::Other(Box::new(Shut)));
        }
        Ok(open)
    }
}

/// The configuration of an agent.
pub(crate) fn config(https_only: bool, timeouts: Timeouts) -> Config {
    Agent::config_builder()
        .http_status_as_error(false)
        .https_only(https_only)
        .proxy(None)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent("Backspin")
        .timeout_resolve(Some(timeouts.resolve))
        .timeout_connect(Some(timeouts.connect))
        .timeout_send_request(Some(timeouts.send_head))
        .timeout_recv_response(Some(timeouts.answer))
        .timeout_per_read(Some(timeouts.per_io))
        .timeout_per_write(Some(timeouts.per_io))
        .max_idle_connections(1)
        .max_idle_connections_per_host(1)
        .max_idle_age(KEPT_FOR)
        .build()
}

/// The body as text, at most [`MAX_TEXT`] bytes; `None` when it broke off.
pub fn read_text(body: &mut Body) -> Option<String> {
    body.with_config().limit(MAX_TEXT).lossy_utf8(true).read_to_string().ok()
}

/// Fills `into` from `body` and reads on to its end (module doc, Connections); how many bytes came.
/// `what` names the call.
pub fn read_into(what: impl Into<Kept>, body: Body, into: &mut [u8]) -> Result<usize, TargetError> {
    let mut reader = body.into_reader();
    let mut filled = 0;
    loop {
        let rest = into.get_mut(filled..).filter(|rest| !rest.is_empty());
        let is_full = rest.is_none();
        match reader.read(rest.unwrap_or(&mut [0])) {
            // More than was asked for, or a line that broke behind the last byte: the bytes are
            // there, and the connection is not kept.
            Ok(1..) | Err(_) if is_full => break,
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) => return Err(io_error(what, &error)),
        }
    }
    Ok(filled)
}

/// Fills `into` with the bytes of an object from `start` on that an answer to a ranged request holds
/// (`held_from`); how many came.
pub fn read_range(
    what: impl Into<Kept> + Clone,
    (status, headers): (StatusCode, &HeaderMap),
    body: Body,
    (asked, into): ((&RemoteRef, u64), &mut [u8]),
) -> Result<usize, TargetError> {
    let said = held_from(what.clone(), (status, headers), &body, asked)?;
    let said = usize::try_from(said).unwrap_or(usize::MAX).min(into.len());
    let read = read_into(what.clone(), body, into.get_mut(..said).unwrap_or_default())?;
    if read < said { Err(broke_off(what)) } else { Ok(read) }
}

/// Hands the bytes of the range of an object that an answer to a ranged request holds (`held_from`) to
/// `into` as they come; how many did.
pub fn fetch_range(
    what: impl Into<Kept> + Clone,
    (status, headers): (StatusCode, &HeaderMap),
    body: Body,
    ((remote, range), into): ((&RemoteRef, ByteRange), &mut dyn Sink),
) -> Result<u64, TargetError> {
    let said = held_from(what.clone(), (status, headers), &body, (remote, range.start))?;
    let most = said.min(range.len);
    let mut reader = body.into_reader();
    let mut came = 0;
    while came < most {
        let room = into.room();
        let left = usize::try_from(most - came).unwrap_or(usize::MAX).min(room.len());
        let read = reader.read(room.get_mut(..left).unwrap_or_default());
        let count = read.map_err(|error| io_error(what.clone(), &error))?;
        if count == 0 {
            return Err(broke_off(what));
        }
        into.came(count).map_err(|_told_by_the_sink| TargetError::stopped(what.clone()))?;
        came += u64::try_from(count).unwrap_or(0);
    }
    // Its end, so the connection can be kept; the bytes are there whatever comes of it.
    let _end = reader.read(&mut [0]);
    Ok(came)
}

/// The bytes of the asked range that an answer to a ranged request holds, for whoever reads
/// them at a pace of their own. They end early only with an error.
pub struct Ranged {
    body: BodyReader<'static>,
    /// Bytes still to come.
    left: u64,
}

impl Ranged {
    pub fn new(
        what: impl Into<Kept> + Clone,
        (status, headers): (StatusCode, &HeaderMap),
        body: Body,
        (remote, range): (&RemoteRef, ByteRange),
    ) -> Result<Self, TargetError> {
        let said = held_from(what, (status, headers), &body, (remote, range.start))?;
        Ok(Self { body: body.into_reader(), left: said.min(range.len) })
    }
}

impl Read for Ranged {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let room = usize::try_from(self.left).unwrap_or(usize::MAX).min(into.len());
        if room == 0 {
            return Ok(0);
        }
        let read = self.body.read(into.get_mut(..room).unwrap_or_default())?;
        if read == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        self.left -= u64::try_from(read).unwrap_or(0);
        if self.left == 0 {
            // Its end, so the connection can be kept; the bytes are there whatever comes of it.
            let _end = self.body.read(&mut [0]);
        }
        Ok(read)
    }
}

fn broke_off(what: impl Into<Kept>) -> TargetError {
    TargetError::of_call(Problem::Unreachable, what, text!("why.answer_broke_off"))
}

/// How many bytes of the object `remote` from `start` on an answer to a ranged request proves that it
/// holds (module doc, An answer proves itself). A server may answer with fewer than it was asked for (the
/// object ends there, or it hands on less at once) or with the whole object, which is taken for a range from
/// its beginning. An answer that begins elsewhere or does not say where is [`Problem::Unsupported`]: bytes
/// of another place are never handed on.
fn held_from(
    what: impl Into<Kept> + Clone,
    (status, headers): (StatusCode, &HeaderMap),
    body: &Body,
    (remote, start): (&RemoteRef, u64),
) -> Result<u64, TargetError> {
    if let Some(etag) = &remote.etag {
        is_of(what.clone(), headers, etag)?;
    }
    let header = headers.get("content-range").and_then(|own| own.to_str().ok());
    if status == StatusCode::PARTIAL_CONTENT || start > 0 {
        let held = header.and_then(range_in).filter(|_| status == StatusCode::PARTIAL_CONTENT);
        return match held.filter(|(first, _)| *first == start) {
            Some((first, last)) => Ok(last - first + 1),
            None => Err(TargetError::of_call(Problem::Unsupported, what, text!("why.other_range"))),
        };
    }
    let size = remote.size.map(ByteSize::as_bytes);
    size.filter(|size| body.content_length() == Some(*size)).ok_or_else(|| unproven(what))
}

/// Whether an answer is of the object with this `etag` (module doc, An answer proves itself).
pub fn is_of(what: impl Into<Kept>, headers: &HeaderMap, etag: &str) -> Result<(), TargetError> {
    let found = headers.get("etag").and_then(|own| own.to_str().ok()).map(bare_etag);
    match found.filter(|found| !found.is_empty()) {
        Some(found) if found == bare_etag(etag) => Ok(()),
        Some(_) => Err(TargetError::of_call(Problem::Replaced, what, text!("s3.replaced"))),
        None => Err(unproven(what)),
    }
}

/// The answer to `what` does not say that it is of what was asked for.
pub fn unproven(what: impl Into<Kept>) -> TargetError {
    TargetError::of_call(Problem::Busy, what, text!("why.unproven"))
}

/// First and last byte in `bytes 0-9/100`, or in `bytes 0-9/*` of a server that does not say the
/// whole length; none for another unit, no range or one that cannot be.
fn range_in(header: &str) -> Option<(u64, u64)> {
    let (range, total) = header.trim().strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = range.split_once('-')?;
    let (first, last): (u64, u64) = (first.trim().parse().ok()?, last.trim().parse().ok()?);
    let is_inside = match total.trim() {
        "*" => true,
        total => last < total.parse().ok()?,
    };
    (first <= last && last < u64::MAX && is_inside).then_some((first, last))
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

    /// Where an add-on's request to a name with these addresses goes, in the order they are tried.
    fn dialled(url: &str, addresses: &[&str]) -> Vec<String> {
        let uri: Uri = url.parse().unwrap();
        let system = addresses.iter().map(|own| addr(own)).collect();
        let config = config(false, Timeouts::PRODUCT);
        match Guarded(Fixed(system)).resolve(&uri, &config, NextTimeout::default()) {
            Ok(open) => open.iter().map(ToString::to_string).collect(),
            Err(ureq::Error::Other(why)) if why.is::<Shut>() => Vec::new(),
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn a_name_leads_an_add_on_over_http_only_home_and_never_to_a_link_local_address() {
        let home = ["192.168.0.7:80", "10.0.0.7:80", "127.0.0.1:80", "[fd00::7]:80", "[::1]:80"];
        assert_eq!(dialled("http://lamp.local/", &home), home);
        let outside = ["203.0.113.7:80", "[2001:db8::7]:80", "[::ffff:203.0.113.7]:80"];
        assert_eq!(dialled("http://lamp.local/", &outside), [""; 0]);
        assert_eq!(dialled("https://lamp.example.com/", &outside), outside);
        // A name that leads to both is dialled at home alone.
        assert_eq!(dialled("http://lamp.local/", &[outside[0], home[0]]), [home[0]]);
        for shut in [
            "169.254.169.254:80",
            "[fe80::1]:80",
            "[::ffff:169.254.169.254]:80",
            "0.0.0.0:80",
            "[::]:80",
            "224.0.0.1:80",
            "255.255.255.255:80",
        ] {
            for url in ["http://lamp.local/", "https://lamp.local/"] {
                assert_eq!(dialled(url, &[shut]), [""; 0], "{url} {shut}");
            }
        }
    }

    /// Every line looks where it dials. No computer has this address.
    #[test]
    fn a_line_is_guarded_from_its_first_call_on() {
        let calls = Lines::new(false, 1, &Limits::default()).calls();
        for _ in 0..2 {
            let line = calls.line("0.0.0.0:9");
            let error = line.agent().get("http://0.0.0.0:9/").call().unwrap_err();
            assert!(matches!(&error, ureq::Error::Other(why) if why.is::<Shut>()), "{error}");
            calls.hang_up();
        }
    }

    #[test]
    fn a_range_is_read_only_from_a_header_that_names_it_whole() {
        assert_eq!(range_in("bytes 0-9/100"), Some((0, 9)));
        assert_eq!(range_in(" bytes 90-99/100 "), Some((90, 99)));
        assert_eq!(range_in("bytes 90-99/*"), Some((90, 99)));
        for other in [
            "bytes */100",
            "items 0-9/100",
            "bytes 9-0/100",
            "bytes 0-100/100",
            "bytes 0-9",
            "bytes 0-9/",
            "bytes 0-18446744073709551615/*",
        ] {
            assert_eq!(range_in(other), None, "{other}");
        }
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
