//! The two network steps of a match report's fetch (`super::io`): HTTPS GETs to the provider's
//! declared hosts, and one GET on the provider's loopback API.
//!
//! - **HTTPS** runs on `ureq`, one agent per fetch thread, set up by the rules of
//!   `bsp_cloud::http` (the workspace's model; that crate brings the cloud targets and their
//!   pacing and is no dependency of the recorder, and the setup is a few lines): no redirect and
//!   no proxy, so a request reaches the host it was built for or nobody; `https` only;
//!   certificates checked by Windows (`rustls-platform-verifier`) with ring as the crypto
//!   provider; a status is an answer, never an error; a host's IPv4 addresses first, since
//!   `ureq` tries addresses one after another. Timeouts (our own): resolving [`RESOLVE`],
//!   connecting with the TLS handshake [`CONNECT`], the wait for the answer's head [`ANSWER`],
//!   each socket read and write [`PER_IO`]. A body is read up to [`MAX_BODY`]; a longer one
//!   fails the step.
//! - **Loopback** runs on the poll client (`crate::poll`): rustls with the provider's one pinned
//!   root as its only verifier, a 500 ms connect and 1 s per read and write, one request on one
//!   connection, dropped after it.
//! - **No secret in an error.** `ureq`'s error texts can hold the request's URL, so a failure
//!   is one of the kinds of [`Unanswered`], named by the error's kind alone. A TLS failure
//!   carries rustls' own reason, which names the certificate fault and nothing of the request.
#![warn(clippy::indexing_slicing)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bsp_integration::{Answer, HeaderValue};
use ureq::config::Config;
use ureq::http::{Request, Uri};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, SendBody};

use crate::poll::{ApiClient, GetError, PinnedRoot};

/// Resolving a name (module doc, HTTPS).
pub(super) const RESOLVE: Duration = Duration::from_secs(5);
/// Connecting with the TLS handshake.
pub(super) const CONNECT: Duration = Duration::from_secs(5);
/// The wait for the answer's head.
pub(super) const ANSWER: Duration = Duration::from_secs(15);
/// Every single socket read and write.
pub(super) const PER_IO: Duration = Duration::from_secs(10);
/// The most bytes of a body that are read.
pub(super) const MAX_BODY: u64 = 8 << 20;

/// Why a network step returned no answer (module doc, No secret in an error).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Unanswered {
    /// The name did not resolve, nothing connected, or the line broke.
    NoConnection,
    TimedOut,
    /// The TLS handshake or a certificate failed, with rustls' reason when it gave one.
    Tls(Option<String>),
    /// The answer was not HTTP within our limits, or its body was longer than [`MAX_BODY`].
    Unreadable,
    /// The request could not be built or sent as asked.
    Unsendable,
}

/// Where the HTTPS step dials.
#[derive(Clone, Copy, Debug)]
enum Origin {
    /// `https://<host>`: the provider.
    Https,
    /// `http://127.0.0.1:<port>`, whatever the host: a test's own server.
    #[cfg(test)]
    Loopback(u16),
}

/// The HTTPS client of one fetch thread (module doc, HTTPS).
pub(super) struct Internet {
    agent: Agent,
    origin: Origin,
}

impl Internet {
    pub(super) fn new() -> Self {
        Self { agent: agent(true), origin: Origin::Https }
    }

    /// A client whose every request goes to the test's server on `127.0.0.1:port`.
    #[cfg(test)]
    pub(super) fn to_loopback(port: u16) -> Self {
        Self { agent: agent(false), origin: Origin::Loopback(port) }
    }

    /// GETs `path` on `host` with `headers`; the caller checked all three (`super::io`).
    pub(super) fn get(
        &self,
        host: &str,
        path: &str,
        headers: &[(&str, HeaderValue<'_>)],
    ) -> Result<Answer, Unanswered> {
        let url = match self.origin {
            Origin::Https => format!("https://{host}{path}"),
            #[cfg(test)]
            Origin::Loopback(port) => format!("http://127.0.0.1:{port}{path}"),
        };
        let mut request = Request::builder().method("GET").uri(url);
        for (name, value) in headers {
            request = request.header(*name, value.text());
        }
        let request = request.body(SendBody::none()).map_err(|_| Unanswered::Unsendable)?;
        let response = self.agent.run(request).map_err(|error| unanswered(&error))?;
        let (head, body) = response.into_parts();
        let retry_after = head.headers.get("retry-after").and_then(|value| value.to_str().ok());
        let retry_after = retry_after.and_then(|seconds| seconds.trim().parse::<u32>().ok());
        let body = body.into_with_config().limit(MAX_BODY).read_to_vec();
        let body = body.map_err(|error| match error {
            ureq::Error::BodyExceedsLimit(_) => Unanswered::Unreadable,
            other => unanswered(&other),
        })?;
        Ok(Answer { status: head.status.as_u16(), retry_after, body })
    }
}

/// The kind of `error` (module doc, No secret in an error).
fn unanswered(error: &ureq::Error) -> Unanswered {
    match error {
        ureq::Error::Timeout(_) => Unanswered::TimedOut,
        ureq::Error::Rustls(error) => Unanswered::Tls(Some(error.to_string())),
        ureq::Error::Tls(_) => Unanswered::Tls(None),
        ureq::Error::Protocol(_)
        | ureq::Error::BodyStalled
        | ureq::Error::BodyExceedsLimit(_)
        | ureq::Error::LargeResponseHeader(..) => Unanswered::Unreadable,
        ureq::Error::RequireHttpsOnly(_) | ureq::Error::BadUri(_) | ureq::Error::Http(_) => {
            Unanswered::Unsendable
        }
        _ => Unanswered::NoConnection,
    }
}

fn agent(https_only: bool) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    let config = Agent::config_builder()
        .http_status_as_error(false)
        .https_only(https_only)
        .proxy(None)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent("Backspin")
        .tls_config(tls)
        .timeout_resolve(Some(RESOLVE))
        .timeout_connect(Some(CONNECT))
        .timeout_send_request(Some(PER_IO))
        .timeout_recv_response(Some(ANSWER))
        .timeout_per_read(Some(PER_IO))
        .timeout_per_write(Some(PER_IO))
        .build();
    Agent::with_parts(config, DefaultConnector::default(), Ipv4First(DefaultResolver::default()))
}

/// The system's resolver, a host's IPv4 addresses first (module doc, HTTPS).
#[derive(Debug)]
struct Ipv4First(DefaultResolver);

impl Resolver for Ipv4First {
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

/// The body of a GET of `path` on `127.0.0.1:port` with `header`, when the API whose
/// certificate chains to `root_pem` answers 200 (module doc, Loopback); else the client's error.
pub(super) fn loopback_get(
    (port, root_pem): (u16, &[u8]),
    path: &str,
    header: (&str, &str),
) -> Result<Vec<u8>, GetError> {
    let root = PinnedRoot::from_pem(root_pem).map_err(GetError::Tls)?;
    let mut client = ApiClient::new(port, root).map_err(GetError::Tls)?;
    client.fetch_with(path, Some(header)).map(<[u8]>::to_vec)
}
