//! The addresses of a host ([`Names`]): IPv4 first, and never waiting for IPv6 once there is one.
//!
//! # Two questions side by side
//! A lookup of both families at once, as `ureq`'s own resolver asks, answers only when Windows is
//! done with both. Windows ends the search for an address that does not exist only when every
//! adapter's DNS server has said so, and a dead adapter that still counts as connected never does
//! \[measured: a cable without a network beside a working Wi-Fi; IPv4 came after 48 ms, "no IPv6"
//! after 11 s, past [`super::RESOLVE`], so no host without IPv6 was reached\]. So each family is a
//! lookup of its own, on a thread of its own that ends with it.
//!
//! # IPv4 first
//! `ureq` tries a host's addresses one after another, not side by side (no Happy Eyeballs), and an
//! address that does not answer keeps the next one waiting for its share of [`super::CONNECT`]. So an
//! address family whose route hangs costs every new connection that budget, though the other family
//! would answer at once \[measured: on a network whose IPv6 route hung, each new connection waited
//! 10.0 to 10.1 s while IPv4 answered in milliseconds; an open took 80 s, 1.1 s with IPv4 first\].
//! IPv6 is still tried after IPv4 when its answer comes within [`LINGER`] of it; a host or a network
//! without IPv4 is reached over IPv6 alone.
//!
//! # No address
//! Whatever kept the name from having one, time included, is `ureq::Error::HostNotFound`: nothing
//! was sent, and the server is not to blame.

use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use ureq::Error;
use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::NextTimeout;

use crate::platform::look_up;

/// How long IPv6 is waited for once IPv4 is there (RFC 8305's Resolution Delay, which it gives the
/// slower family).
const LINGER: Duration = Duration::from_millis(50);
/// The addresses `ureq` takes of a host (`ureq` 3.6.0, `resolver.rs`: `MAX_ADDRS`).
const MOST: usize = 16;

/// A family of addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Family {
    V4,
    V6,
}

/// The addresses of a name in one family; none when it has none or nobody could say.
type LookUp = dyn Fn(&str, Family) -> Vec<IpAddr> + Send + Sync;

/// The system's resolver, asked as the module doc says.
#[derive(Clone)]
pub struct Names(Arc<LookUp>);

impl Default for Names {
    fn default() -> Self {
        Self(Arc::new(look_up))
    }
}

impl fmt::Debug for Names {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Names").finish_non_exhaustive()
    }
}

impl Names {
    /// Asks for `host` in one family. A thread that does not start is an answer that never comes.
    fn ask(&self, host: &str, family: Family) -> Receiver<Vec<IpAddr>> {
        let (tells, hears) = channel();
        let (look_up, host) = (Arc::clone(&self.0), host.to_owned());
        let asking = thread::Builder::new().name("bsp-cloud-name".to_owned());
        let started = asking.spawn(move || {
            // Nobody hears it any more when the other family was enough.
            let _unheard = tells.send(look_up(&host, family));
        });
        if let Err(error) = started {
            tracing::warn!("No thread to look a name up: {error}");
        }
        hears
    }

    /// The addresses of `host`, each family waited for at most `whole`.
    fn addresses(&self, host: &str, whole: Duration) -> Vec<IpAddr> {
        let (v4, v6) = (self.ask(host, Family::V4), self.ask(host, Family::V6));
        // `None`: its time is over, and the other family had the same.
        let first = v4.recv_timeout(whole).ok();
        let left = match &first {
            Some(found) if found.is_empty() => whole,
            Some(_) => LINGER,
            None => Duration::ZERO,
        };
        let mut found = first.unwrap_or_default();
        found.extend(v6.recv_timeout(left).unwrap_or_default());
        found
    }
}

impl Resolver for Names {
    fn resolve(
        &self,
        uri: &Uri,
        _config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        let host = uri.host().ok_or(Error::HostNotFound)?;
        // An IPv6 address stands in brackets in an address.
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let usual = if uri.scheme_str() == Some("https") { 443 } else { 80 };
        let port = uri.port_u16().unwrap_or(usual);
        let found = match host.parse() {
            Ok(address) => vec![address],
            Err(_) => self.addresses(host, *timeout.after),
        };
        let mut addresses = self.empty();
        for address in found.into_iter().take(MOST) {
            addresses.push(SocketAddr::new(address, port));
        }
        if addresses.is_empty() { Err(Error::HostNotFound) } else { Ok(addresses) }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::super::{Timeouts, config};
    use super::*;

    const V4: [&str; 2] = ["192.0.2.1", "192.0.2.2"];
    const V6: [&str; 2] = ["2001:db8::1", "2001:db8::2"];

    fn read(addresses: &[&str]) -> Vec<IpAddr> {
        addresses.iter().map(|own| own.parse().unwrap()).collect()
    }

    fn resolved(names: &Names, url: &str) -> Result<Vec<String>, Error> {
        let config = config(true, Timeouts::PRODUCT);
        let found = names.resolve(&url.parse().unwrap(), &config, NextTimeout::default())?;
        Ok(found.iter().map(ToString::to_string).collect())
    }

    /// Regression: with a dead cable beside a working Wi-Fi, Windows took 11 s to say that a host has no
    /// IPv6 address, and Backspin gave up after 10 s though it had the IPv4 one. Here IPv6 is never
    /// answered and the lookup has no bound, so with the fault the test does not end.
    #[test]
    fn a_host_with_an_ipv4_address_is_reached_though_ipv6_is_never_answered() {
        let (lets_go, held) = channel::<()>();
        let held = Mutex::new(held);
        let names = Names(Arc::new(move |_: &str, family| match family {
            Family::V4 => read(&V4),
            Family::V6 => {
                let _let_go = held.lock().unwrap().recv();
                Vec::new()
            }
        }));
        let found = resolved(&names, "https://cloud.example/").unwrap();
        assert_eq!(found, ["192.0.2.1:443", "192.0.2.2:443"]);
        drop(lets_go);
    }

    #[test]
    fn a_host_without_ipv4_is_reached_over_ipv6_and_one_without_both_is_not_found() {
        let only_v6 = Names(Arc::new(|_: &str, family| match family {
            Family::V4 => Vec::new(),
            Family::V6 => read(&V6),
        }));
        let found = resolved(&only_v6, "https://cloud.example:8443/").unwrap();
        assert_eq!(found, ["[2001:db8::1]:8443", "[2001:db8::2]:8443"]);
        let none = Names(Arc::new(|_: &str, _| Vec::new()));
        let error = resolved(&none, "https://cloud.example/").unwrap_err();
        assert!(matches!(error, Error::HostNotFound), "{error}");
    }

    #[test]
    fn an_address_is_taken_as_it_is_and_never_looked_up() {
        let names = Names(Arc::new(|host: &str, _| panic!("{host} was looked up")));
        assert_eq!(resolved(&names, "http://127.0.0.1/").unwrap(), ["127.0.0.1:80"]);
        assert_eq!(resolved(&names, "https://[::1]:9000/").unwrap(), ["[::1]:9000"]);
    }

    /// The name of this PC itself is answered without a network.
    #[test]
    fn windows_answers_each_family_with_its_own_addresses() {
        assert_eq!(look_up("localhost", Family::V4), read(&["127.0.0.1"]));
        assert!(look_up("localhost", Family::V6).iter().all(IpAddr::is_ipv6));
        assert_eq!(look_up("no\0name", Family::V4), read(&[]));
    }
}
