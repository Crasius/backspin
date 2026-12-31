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
//! `ureq` asks before every request, also for a connection it kept. So whoever asks for what is being
//! looked up already hears that answer: at most one thread runs for a name and family, and what is
//! held for it goes with it. Nothing is kept here at idle; what was answered, Windows keeps.
//!
//! # IPv4 first
//! `ureq` tries a host's addresses one after another, not side by side (no Happy Eyeballs), and an
//! address that does not answer keeps the next one waiting for its share of [`super::CONNECT`]. So an
//! address family whose route hangs costs every new connection that budget, though the other family
//! would answer at once \[measured: on a network whose IPv6 route hung, each new connection waited
//! 10.0 to 10.1 s while IPv4 answered in milliseconds; an open took 80 s, 1.1 s with IPv4 first\].
//! IPv6 is still tried after IPv4 when its answer comes within [`V6_AFTER`] of it, and a host without
//! IPv4 is reached over IPv6 alone, at the latest [`V4_AFTER`] after that answer. An address this PC has
//! no route to is worth no such hurry: a network with IPv6 alone waits for the IPv6 answer.
//!
//! # No address
//! Whatever kept the name from having one, time included, is `ureq::Error::HostNotFound`: nothing
//! was sent, and the server is not to blame.

use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use bsp_model::time::{Clock as _, QpcClock};
use ureq::Error;
use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::NextTimeout;

use super::RESOLVE;
use crate::platform::{has_route, look_up};

/// How long IPv6 is waited for once IPv4 is there (RFC 8305's Resolution Delay, which it gives the
/// slower family).
const V6_AFTER: Duration = Duration::from_millis(50);
/// The same for IPv4 once IPv6 is there (our own): longer, since IPv4 is the one that goes first.
const V4_AFTER: Duration = Duration::from_millis(500);
/// The addresses `ureq` takes of a host (`ureq` 3.5.1, `resolver.rs`: `MAX_ADDRS`).
const MOST: usize = 16;

/// A family of addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Family {
    V4,
    V6,
}

/// The addresses of a name in one family; none when it has none or nobody could say.
type LookUp = dyn Fn(&str, Family) -> Vec<IpAddr> + Send + Sync;
/// What one family has.
type Answer = (Family, Vec<IpAddr>);
/// Who waits for each name and family that is being looked up.
type Running = HashMap<(String, Family), Vec<Sender<Answer>>>;

/// The lookups that run now, each with those who wait for it (module doc, Two questions).
struct Lookups {
    look_up: Box<LookUp>,
    running: Mutex<Running>,
}

impl Lookups {
    fn new(look_up: impl Fn(&str, Family) -> Vec<IpAddr> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { look_up: Box::new(look_up), running: Mutex::default() })
    }

    fn running(&self) -> MutexGuard<'_, Running> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has `tells` hear what `host` has in `family`; it goes unheard when no thread starts.
    fn ask(self: &Arc<Self>, host: &str, family: Family, tells: Sender<Answer>) {
        let asked = (host.to_owned(), family);
        let mut running = self.running();
        if let Some(waiting) = running.get_mut(&asked) {
            waiting.push(tells);
            return;
        }
        running.insert(asked.clone(), vec![tells]);
        drop(running);
        let (own, looked_up) = (Arc::clone(self), asked.clone());
        let started = thread::Builder::new().name("bsp-cloud-name".to_owned()).spawn(move || {
            let found = (own.look_up)(&looked_up.0, family);
            let waiting = own.running().remove(&looked_up).unwrap_or_default();
            for tells in waiting {
                // Nobody hears it any more when the other family was enough.
                let _unheard = tells.send((family, found.clone()));
            }
        });
        if let Err(error) = started {
            tracing::warn!("No thread to look a name up: {error}");
            self.running().remove(&asked);
        }
    }
}

/// The system's resolver, asked as the module doc says.
#[derive(Clone)]
pub struct Names(Arc<Lookups>);

impl Default for Names {
    fn default() -> Self {
        static SYSTEM: OnceLock<Arc<Lookups>> = OnceLock::new();
        Self(Arc::clone(SYSTEM.get_or_init(|| Lookups::new(look_up))))
    }
}

impl fmt::Debug for Names {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Names").finish_non_exhaustive()
    }
}

impl Names {
    /// The address a request to `host` tries first; it takes at most [`RESOLVE`].
    pub fn first(&self, host: &str) -> Option<IpAddr> {
        self.of(host, RESOLVE).into_iter().next()
    }

    /// The addresses of `host`, which may be one itself, waited for at most `whole`.
    fn of(&self, host: &str, whole: Duration) -> Vec<IpAddr> {
        // An IPv6 address stands in brackets in an address.
        let host = host.trim_start_matches('[').trim_end_matches(']');
        host.parse().map_or_else(|_| self.addresses(host, whole), |own| vec![own])
    }

    fn addresses(&self, host: &str, whole: Duration) -> Vec<IpAddr> {
        let (tells, hears) = channel();
        self.0.ask(host, Family::V4, tells.clone());
        self.0.ask(host, Family::V6, tells);
        both(&hears, whole)
    }
}

/// The answers of both families as far as they are waited for, IPv4 first.
fn both(hears: &Receiver<Answer>, whole: Duration) -> Vec<IpAddr> {
    let began = QpcClock.now();
    let Ok((family, mut found)) = hears.recv_timeout(whole) else { return Vec::new() };
    let passed = u64::try_from(QpcClock.now().since(began).as_millis()).unwrap_or(0);
    let left = whole.saturating_sub(Duration::from_millis(passed));
    if let Ok((_, other)) = hears.recv_timeout(wait_after(family, &found, left, has_route)) {
        found.extend(other);
    }
    // A stable sort: each family keeps the system's order.
    found.sort_by_key(IpAddr::is_ipv6);
    found
}

/// How long the other family is waited for once `family` has `found`, with `left` of the time.
fn wait_after(
    family: Family,
    found: &[IpAddr],
    left: Duration,
    has_route: impl Fn(IpAddr) -> bool,
) -> Duration {
    let is_enough = found.iter().any(|own| has_route(*own));
    match family {
        _ if !is_enough => left,
        Family::V4 => left.min(V6_AFTER),
        Family::V6 => left.min(V4_AFTER),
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
        let usual = if uri.scheme_str() == Some("https") { 443 } else { 80 };
        let port = uri.port_u16().unwrap_or(usual);
        let mut addresses = self.empty();
        for address in self.of(host, *timeout.after).into_iter().take(MOST) {
            addresses.push(SocketAddr::new(address, port));
        }
        if addresses.is_empty() { Err(Error::HostNotFound) } else { Ok(addresses) }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Timeouts, config};
    use super::*;

    // Addresses of this PC itself, which has a way to them without a network.
    const V4: [&str; 2] = ["127.0.0.1", "127.0.0.2"];
    const V6: [&str; 2] = ["::1", "::1"];

    fn read(addresses: &[&str]) -> Vec<IpAddr> {
        addresses.iter().map(|own| own.parse().unwrap()).collect()
    }

    fn resolved(names: &Names, url: &'static str) -> Result<Vec<String>, Error> {
        let config = config(true, Timeouts::PRODUCT);
        let found = names.resolve(&Uri::from_static(url), &config, NextTimeout::default())?;
        Ok(found.iter().map(ToString::to_string).collect())
    }

    /// Regression: with a dead cable beside a working Wi-Fi, Windows took 11 s to say that a host has no
    /// IPv6 address, and Backspin gave up after 10 s though it had the IPv4 one. Here one family is not
    /// answered before the test lets go and the lookup has no bound, so with the fault the test does not
    /// end. Many requests meanwhile leave one thread, not one each.
    #[test]
    fn a_host_is_reached_over_one_family_while_the_other_is_not_answered() {
        for (silent, there, reached) in [
            (Family::V6, V4, ["127.0.0.1:443", "127.0.0.2:443"]),
            (Family::V4, V6, ["[::1]:443", "[::1]:443"]),
        ] {
            let (lets_go, held) = channel::<()>();
            let (held, (called, calls)) = (Mutex::new(held), channel());
            let names = Names(Lookups::new(move |_, family| {
                if family != silent {
                    return read(&there);
                }
                called.send(()).unwrap();
                let _let_go = held.lock().unwrap().recv();
                Vec::new()
            }));
            for _ in 0..3 {
                assert_eq!(resolved(&names, "https://cloud.example/").unwrap(), reached);
            }
            drop((lets_go, names));
            // It ends once the last thread is gone.
            assert_eq!(calls.iter().count(), 1, "{silent:?}");
        }
    }

    #[test]
    fn ipv4_comes_first_whichever_was_answered_first() {
        let ipv4 = (Family::V4, read(&V4));
        let ipv6 = (Family::V6, read(&V6));
        for answers in [[ipv4.clone(), ipv6.clone()], [ipv6, ipv4]] {
            let (tells, hears) = channel();
            for own in answers {
                tells.send(own).unwrap();
            }
            assert_eq!(both(&hears, Duration::MAX), read(&[V4, V6].concat()));
        }
    }

    /// Regression: the second family got the whole time anew, and in a network with IPv6 alone an IPv4
    /// address that came first left IPv6 only a moment.
    #[test]
    fn the_other_family_has_what_is_left_and_only_a_moment_once_there_is_a_way() {
        let (second, short) = (Duration::from_secs(1), Duration::from_millis(1));
        for (family, found, left, is_routed, waits) in [
            (Family::V4, &V4[..], second, true, V6_AFTER),
            (Family::V6, &V6[..], second, true, V4_AFTER),
            (Family::V4, &V4[..], short, true, short),
            (Family::V6, &V6[..], short, true, short),
            (Family::V4, &V4[..], second, false, second),
            (Family::V4, &[], second, true, second),
        ] {
            let wait = wait_after(family, &read(found), left, |_| is_routed);
            assert_eq!(wait, waits, "{family:?} {found:?} {left:?} {is_routed}");
        }
    }

    #[test]
    fn a_host_without_any_address_is_not_found() {
        let names = Names(Lookups::new(|_, _| Vec::new()));
        let error = resolved(&names, "https://cloud.example/").unwrap_err();
        assert!(matches!(error, Error::HostNotFound), "{error}");
    }

    #[test]
    fn an_address_is_taken_as_it_is_and_never_looked_up() {
        let names = Names(Lookups::new(|_, _| read(&V4)));
        assert_eq!(resolved(&names, "http://127.0.0.1/").unwrap(), ["127.0.0.1:80"]);
        assert_eq!(resolved(&names, "https://[::1]:9000/").unwrap(), ["[::1]:9000"]);
    }

    /// The name of this PC itself is answered without a network. It has no IPv6 address where IPv6 is
    /// switched off.
    #[test]
    fn windows_answers_each_family_with_its_own_addresses() {
        assert_eq!(look_up("localhost", Family::V4), read(&["127.0.0.1"]));
        let ipv6 = look_up("localhost", Family::V6);
        assert!(ipv6.is_empty() || ipv6 == read(&["::1"]), "{ipv6:?}");
        assert_eq!(look_up("no\0name", Family::V4), read(&[]));
    }
}
