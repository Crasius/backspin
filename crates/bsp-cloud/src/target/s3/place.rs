//! Where an S3 target is, and which places this module connects to (rule `desktop`, Network).
//!
//! An endpoint is `https://<host>[:port]`. Plain `http` is taken only when its host is a
//! loopback address written as one (`127.0.0.1`, `[::1]`): the test server. A host name is
//! never loopback here, whatever it resolves to, because a hosts file decides that. An
//! endpoint with a user name, a query or a fragment is refused: a secret has no place in the
//! settings file.
//!
//! An object's full name is the target's prefix, a slash and its name under the prefix
//! ([`full_name`]). A name with an empty, `.` or `..` segment is refused: a URL resolves those
//! like a path and would name another object, or with path addressing another bucket
//! \[docs: `rusty_s3::Bucket`, Object keys\].

use std::net::{IpAddr, SocketAddr};

use rusty_s3::{Bucket, UrlStyle};
use ureq::http::Uri;

use crate::settings::{Addressing, S3Target as S3Settings};

use super::endpoint::region_in_host;
use crate::target::{Problem, TargetError};

/// The region a target without one is signed for, unless its endpoint names one
/// (`super::endpoint`): what `MinIO` and other self-hosted servers take, Amazon's oldest region.
const DEFAULT_REGION: &str = "us-east-1";

/// The bucket of `settings`, or why this module does not connect to it (module doc).
pub(super) fn bucket_of(settings: &S3Settings) -> Result<Bucket, TargetError> {
    let endpoint = settings.endpoint.trim();
    let uri: Uri = endpoint.parse().map_err(|_| bad("the endpoint is not a URL"))?;
    let host = uri.host().ok_or_else(|| bad("the endpoint has no host"))?;
    let authority = uri.authority().map_or("", |authority| authority.as_str());
    if authority.contains('@') || uri.query().is_some() || endpoint.contains('#') {
        return Err(bad("the endpoint holds more than a host and a port"));
    }
    match uri.scheme_str() {
        Some("https") => {}
        Some("http") if is_loopback(host) => {}
        Some("http") => {
            return Err(bad(
                "the endpoint must be https; plain http is taken only for a loopback address",
            ));
        }
        _ => return Err(bad("the endpoint must start with https://")),
    }
    if settings.bucket.trim().is_empty() {
        return Err(bad("the bucket has no name"));
    }
    let region = match settings.region.trim() {
        "" => region_in_host(host).unwrap_or_else(|| DEFAULT_REGION.to_owned()),
        region => region.to_owned(),
    };
    let style = match settings.addressing {
        Addressing::Path => UrlStyle::Path,
        Addressing::VirtualHost => UrlStyle::VirtualHost,
    };
    let url = endpoint.parse().map_err(|_| bad("the endpoint is not a URL"))?;
    Bucket::new(url, style, settings.bucket.trim().to_owned(), region).map_err(|_| {
        bad("the endpoint and the bucket's name do not make a URL with this addressing")
    })
}

/// One address of the host `bucket` is reached at: the address itself when the endpoint names
/// one, else what the system's resolver answers for the name, which may take until the
/// resolver's own timeout.
pub(super) fn address_of(bucket: &Bucket) -> Result<IpAddr, TargetError> {
    let unresolved =
        || TargetError::new(Problem::Unreachable, "the target's name could not be resolved");
    let addresses = bucket.base_url().socket_addrs(|| None).map_err(|_| unresolved())?;
    addresses.first().map(SocketAddr::ip).ok_or_else(unresolved)
}

/// Whether `host` is a loopback address written as one.
fn is_loopback(host: &str) -> bool {
    let host = host.strip_prefix('[').and_then(|host| host.strip_suffix(']')).unwrap_or(host);
    host.parse::<IpAddr>().is_ok_and(|address| address.is_loopback())
}

/// The full name of the object `name` under `prefix` (module doc).
pub(super) fn full_name(prefix: &str, name: &str) -> Result<String, TargetError> {
    let prefix = prefix.trim_matches('/');
    let full = if prefix.is_empty() { name.to_owned() } else { format!("{prefix}/{name}") };
    let sound = full.split('/').all(|segment| !matches!(segment, "" | "." | ".."))
        && !full.chars().any(char::is_control);
    if sound {
        Ok(full)
    } else {
        Err(TargetError::new(Problem::Rejected, "the file's name cannot name an object"))
    }
}

fn bad(what: &str) -> TargetError {
    TargetError::new(Problem::BadSetup, what)
}

#[cfg(test)]
mod tests {
    use crate::settings::S3Provider;

    use super::*;

    fn settings(endpoint: &str, addressing: Addressing) -> S3Settings {
        S3Settings {
            provider: S3Provider::Other,
            endpoint: endpoint.to_owned(),
            region: String::new(),
            bucket: "clips".to_owned(),
            prefix: "backspin".to_owned(),
            addressing,
        }
    }

    #[test]
    fn an_endpoint_is_https_or_a_loopback_address() {
        for taken in [
            "https://s3.eu-central-003.backblazeb2.com",
            "https://account.r2.cloudflarestorage.com",
            "https://nas.example:9000",
            "http://127.0.0.1:9000",
            "http://[::1]:9000",
            "https://127.0.0.1:9000",
        ] {
            assert!(bucket_of(&settings(taken, Addressing::Path)).is_ok(), "{taken}");
        }
        for refused in [
            "http://s3.amazonaws.com",
            "http://localhost:9000",
            "http://192.168.1.10:9000",
            "http://127.0.0.1.example.com",
            "ftp://127.0.0.1",
            "s3.amazonaws.com",
            "https://key:secret@s3.amazonaws.com",
            "https://s3.amazonaws.com/?x=1",
            "",
        ] {
            let error = bucket_of(&settings(refused, Addressing::Path)).unwrap_err();
            assert!(error.is(Problem::BadSetup), "{refused}: {error}");
            assert!(!error.what.contains("secret"), "the endpoint is not echoed");
        }
    }

    #[test]
    fn the_bucket_goes_into_the_path_or_the_host() {
        let path = bucket_of(&settings("https://s3.example.com", Addressing::Path)).unwrap();
        assert_eq!(path.base_url().as_str(), "https://s3.example.com/clips/");
        assert_eq!(path.region(), DEFAULT_REGION);
        // A B2 endpoint names its region; a region in the settings wins.
        let b2 = "https://s3.eu-central-003.backblazeb2.com";
        assert_eq!(bucket_of(&settings(b2, Addressing::Path)).unwrap().region(), "eu-central-003");
        let aws = settings("https://s3.eu-west-1.amazonaws.com", Addressing::VirtualHost);
        assert_eq!(bucket_of(&aws).unwrap().region(), "eu-west-1");
        let set = S3Settings { region: "us-west-004".to_owned(), ..settings(b2, Addressing::Path) };
        assert_eq!(bucket_of(&set).unwrap().region(), "us-west-004");
        for other in ["https://s3.backblazeb2.com", "https://s3.a.b.backblazeb2.com"] {
            let bucket = bucket_of(&settings(other, Addressing::Path)).unwrap();
            assert_eq!(bucket.region(), DEFAULT_REGION, "{other}");
        }
        let host = bucket_of(&settings("https://s3.example.com", Addressing::VirtualHost)).unwrap();
        assert_eq!(host.base_url().as_str(), "https://clips.s3.example.com/");
        let no_bucket = S3Settings {
            bucket: " ".to_owned(),
            ..settings("https://a.example", Addressing::Path)
        };
        assert!(bucket_of(&no_bucket).unwrap_err().is(Problem::BadSetup));
        let ip_host = bucket_of(&settings("http://127.0.0.1:9000", Addressing::VirtualHost));
        assert!(ip_host.unwrap_err().is(Problem::BadSetup), "no bucket in front of an address");
    }

    #[test]
    fn an_object_name_stays_under_the_prefix() {
        assert_eq!(full_name("backspin", "cs2/a b.mp4").unwrap(), "backspin/cs2/a b.mp4");
        assert_eq!(full_name("", "cs2/a.mp4").unwrap(), "cs2/a.mp4");
        for wrong in ["", "/a.mp4", "cs2//a.mp4", "../other/a.mp4", "cs2/./a.mp4", "cs2/a\n.mp4"] {
            assert!(full_name("p", wrong).unwrap_err().is(Problem::Rejected), "{wrong:?}");
        }
    }
}
