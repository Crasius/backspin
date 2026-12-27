//! The hosts this add-on speaks to, in one place: the service and the stores its signed
//! addresses may point at. The manifest names the same ones (`crate::addon`).
//!
//! An address the service hands out (a part, a read, the account page) is used only when it is
//! `https` on one of them (`Hosts::may_fetch`, `Hosts::may_open`): a wrong or a forged answer
//! never sends a clip or the browser anywhere else. A test's service lies on loopback
//! ([`Hosts::loopback`]) and may name loopback addresses only.
//!
//! The bounds in real time of the calls to them are here too. A call to a test's service has none:
//! it ends with an answer or a closed connection. The resource guard suspends a test run for longer
//! than any bound of ours, and a call that ran out meanwhile failed tests of something else.

use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs as _};
use std::sync::Arc;
use std::time::Duration;

use bsp_addon_kit::uploads::line::Address;
use bsp_cloud::http::Timeouts;
use bsp_cloud::target::{Problem, TargetError};
use bsp_i18n::text;
use ureq::http::Uri;

/// The service.
pub const SERVICE: &str = "cloud.backspin-clips.com";
/// The stores in the EU that may hold a clip: one at Backblaze, three at Hetzner, ours at
/// Cloudflare and a name of our own. The service says with each address which one it is. An
/// installed copy looks for no update, so it knows them all before a clip lies there. Each address
/// stands alone or behind a bucket's name.
pub const STORES: [&str; 6] = [
    "s3.eu-central-003.backblazeb2.com",
    "fsn1.your-objectstorage.com",
    "nbg1.your-objectstorage.com",
    "hel1.your-objectstorage.com",
    "3cb3298304803a2f049fc2786d531a04.eu.r2.cloudflarestorage.com",
    "media.backspin-clips.com",
];

/// No bound a test meets: a day.
const NONE: Duration = Duration::from_hours(24);

/// Where the service is and what its answers may point at (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hosts {
    /// `<scheme>://<host>[:<port>]`, without a slash at the end.
    base: String,
    is_loopback: bool,
}

impl Hosts {
    /// The product's: [`SERVICE`] and [`STORES`].
    pub fn product() -> Self {
        Self { base: format!("https://{SERVICE}"), is_loopback: false }
    }

    /// A test's service on `port` of this PC.
    pub fn loopback(port: u16) -> Self {
        Self { base: format!("http://127.0.0.1:{port}"), is_loopback: true }
    }

    /// The service's address with `path`, which starts with a slash.
    pub(crate) fn service(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// Where the service is, for the route the quiet line watches. The clips' bytes go to a store
    /// beside it, whose name only a running upload knows; both lie beyond this PC's one way out.
    pub(crate) fn address(&self) -> Address {
        if self.is_loopback {
            return Address::Known(IpAddr::V4(Ipv4Addr::LOCALHOST));
        }
        Address::Named(Arc::new(|| {
            let found = (SERVICE, 443).to_socket_addrs().ok().and_then(|mut found| found.next());
            let unknown = || TargetError::new(Problem::Unreachable, text!("why.no_address"));
            found.map(|address| address.ip()).ok_or_else(unknown)
        }))
    }

    /// Every call goes over `https`.
    pub(crate) const fn https_only(&self) -> bool {
        !self.is_loopback
    }

    /// The bounds of a line to them (module doc).
    pub(crate) const fn timeouts(&self) -> Timeouts {
        if self.is_loopback {
            return Timeouts {
                resolve: NONE,
                connect: NONE,
                send_head: NONE,
                answer: NONE,
                per_io: NONE,
            };
        }
        Timeouts::PRODUCT
    }

    /// `bound` for the whole of a call (module doc).
    pub(crate) fn within(&self, bound: Duration) -> Option<Duration> {
        (!self.is_loopback).then_some(bound)
    }

    /// Whether bytes may go to or come from `address`.
    pub(crate) fn may_fetch(&self, address: &str) -> bool {
        let bucket = |host: &str| {
            STORES.iter().any(|store| {
                host.strip_suffix(store)
                    .is_some_and(|front| front.is_empty() || front.ends_with('.'))
            })
        };
        self.allows(address, |host| host == SERVICE || bucket(host))
    }

    /// Whether the browser may be sent to `address`: a page of the service.
    pub(crate) fn may_open(&self, address: &str) -> bool {
        self.allows(address, |host| host == SERVICE)
    }

    fn allows(&self, address: &str, named: impl Fn(&str) -> bool) -> bool {
        let Ok(uri) = address.parse::<Uri>() else { return false };
        let (Some(scheme), Some(authority)) = (uri.scheme_str(), uri.authority()) else {
            return false;
        };
        if authority.as_str().contains('@') {
            return false;
        }
        let host = authority.host();
        if self.is_loopback {
            return scheme == "http" && matches!(host, "127.0.0.1" | "localhost");
        }
        scheme == "https"
            && authority.port_u16().is_none_or(|port| port == 443)
            && named(&host.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_on_the_hosts_of_the_manifest_is_dialled() {
        let hosts = Hosts::product();
        for good in [
            "https://cloud.backspin-clips.com/account",
            "https://s3.eu-central-003.backblazeb2.com/bucket/a?X-Amz-Signature=1",
            "https://bucket.S3.eu-central-003.backblazeb2.com:443/a",
            "https://fsn1.your-objectstorage.com/bucket/a",
            "https://3cb3298304803a2f049fc2786d531a04.eu.r2.cloudflarestorage.com/bucket/a",
            "https://media.backspin-clips.com/a",
        ] {
            assert!(hosts.may_fetch(good), "{good}");
        }
        for bad in [
            "http://cloud.backspin-clips.com/account",
            "https://evils3.eu-central-003.backblazeb2.com/a",
            "https://s3.eu-central-003.backblazeb2.com.evil.example/a",
            "https://cloud.backspin-clips.com@evil.example/a",
            "https://cloud.backspin-clips.com:8443/a",
            "http://127.0.0.1:9000/a",
            "file:///C:/Windows/notepad.exe",
            "https://s3.us-west-004.backblazeb2.com/a",
            "https://your-objectstorage.com/a",
            "https://other.eu.r2.cloudflarestorage.com/a",
            "https://backspin-clips.com/a",
            "/account",
            "",
        ] {
            assert!(!hosts.may_fetch(bad) && !hosts.may_open(bad), "{bad}");
        }
        assert!(
            !hosts.may_open("https://s3.eu-central-003.backblazeb2.com/"),
            "the browser: pages only"
        );
        let test = Hosts::loopback(9000);
        assert!(test.may_fetch("http://127.0.0.1:9001/part"));
        assert!(!test.may_fetch("https://cloud.backspin-clips.com/part"));
    }
}
