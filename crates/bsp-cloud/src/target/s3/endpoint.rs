//! What an endpoint the user typed says: the URL with its scheme ([`with_scheme`]) and the
//! region its host names ([`region_of`]). The settings page asks for the endpoint only, copied
//! from the provider's console, and the region follows from it; only a provider without a
//! pattern keeps a region field.
//!
//! **The patterns.** Amazon S3: `s3.<region>.amazonaws.com`, `s3.dualstack.<region>`,
//! `s3-fips.<region>` and `s3-fips.dualstack.<region>` \[docs:
//! <https://docs.aws.amazon.com/general/latest/gr/s3.html>, the endpoint table\], and the dash
//! form `s3-<region>.amazonaws.com` \[docs:
//! <https://docs.aws.amazon.com/AmazonS3/latest/userguide/VirtualHosting.html>, "Some older
//! Amazon S3 Regions support endpoints that contain a dash"\]. Backblaze B2:
//! `s3.<region>.backblazeb2.com` \[docs:
//! <https://www.backblaze.com/apidocs/introduction-to-the-s3-compatible-api>\]. Cloudflare R2
//! is always signed for `auto`, whatever its host. `MinIO` and other S3-compatible stores have no
//! pattern: their region is typed, and an empty one is signed for `us-east-1`
//! (`super::place`). A host reads without regard to case, and the region comes back in lower
//! case.
//!
//! **The scheme.** Consoles show the host alone (B2: `s3.eu-central-003.backblazeb2.com`), so
//! an endpoint without `://` gets `https://`. This is the one place that adds it; the settings
//! run every target through it (`crate::settings`), so a saved endpoint always has one.

use crate::settings::S3Provider;

/// The region an endpoint gives a target of its provider ([`region_of`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndpointRegion {
    /// The region to sign for, from the endpoint or the provider.
    Named(String),
    /// The provider has a pattern and this endpoint does not follow it.
    Unnamed,
    /// The provider has no pattern: the region is the user's to type.
    Typed,
}

/// `endpoint` without spaces and trailing slashes, with `https://` in front when it names no
/// scheme and its scheme in lower case (module doc); empty stays empty.
pub fn with_scheme(endpoint: &str) -> String {
    let endpoint = endpoint.trim().trim_end_matches('/');
    match endpoint.split_once("://") {
        _ if endpoint.is_empty() => String::new(),
        Some((scheme, rest)) => format!("{}://{rest}", scheme.to_ascii_lowercase()),
        None => format!("https://{endpoint}"),
    }
}

/// The region a target of `provider` at `endpoint` is signed for (module doc).
pub fn region_of(provider: S3Provider, endpoint: &str) -> EndpointRegion {
    match provider {
        S3Provider::CloudflareR2 => EndpointRegion::Named("auto".to_owned()),
        S3Provider::MinIo | S3Provider::Other => EndpointRegion::Typed,
        S3Provider::AmazonS3 | S3Provider::BackblazeB2 => region_in_host(&host_of(endpoint))
            .map_or(EndpointRegion::Unnamed, EndpointRegion::Named),
    }
}

/// The region `host` names by one of the patterns (module doc), whatever the provider.
pub fn region_in_host(host: &str) -> Option<String> {
    const AMAZON: &[&str] = &["s3.", "s3.dualstack.", "s3-fips.", "s3-fips.dualstack.", "s3-"];
    const B2: &[&str] = &["s3."];
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let (prefixes, rest) = [(".amazonaws.com", AMAZON), (".backblazeb2.com", B2)]
        .into_iter()
        .find_map(|(domain, prefixes)| Some((prefixes, host.strip_suffix(domain)?)))?;
    prefixes.iter().find_map(|prefix| {
        let region = rest.strip_prefix(prefix)?;
        let named = !region.is_empty()
            && region.starts_with(|c: char| c.is_ascii_lowercase())
            && region.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        named.then(|| region.to_owned())
    })
}

/// The host of `endpoint`: without its scheme, path and port.
fn host_of(endpoint: &str) -> String {
    let endpoint = endpoint.trim();
    let rest = endpoint.split_once("://").map_or(endpoint, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    host.split(':').next().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(region: &str) -> EndpointRegion {
        EndpointRegion::Named(region.to_owned())
    }

    #[test]
    fn a_typed_endpoint_gets_https_unless_it_names_a_scheme() {
        assert_eq!(
            with_scheme(" s3.eu-central-003.backblazeb2.com/ "),
            "https://s3.eu-central-003.backblazeb2.com"
        );
        assert_eq!(with_scheme("https://s3.example.com//"), "https://s3.example.com");
        assert_eq!(with_scheme("http://127.0.0.1:9000"), "http://127.0.0.1:9000");
        assert_eq!(with_scheme("HTTPS://S3.Example.com"), "https://S3.Example.com");
        assert_eq!(with_scheme("  "), "");
    }

    #[test]
    fn amazon_and_b2_endpoints_name_their_region() {
        for (endpoint, region) in [
            ("s3.eu-central-003.backblazeb2.com", "eu-central-003"),
            ("https://s3.us-west-004.backblazeb2.com/", "us-west-004"),
            ("HTTPS://S3.EU-CENTRAL-003.BackblazeB2.com", "eu-central-003"),
            ("https://s3.eu-central-1.amazonaws.com", "eu-central-1"),
            ("s3.dualstack.eu-west-1.amazonaws.com", "eu-west-1"),
            ("https://s3-fips.us-east-2.amazonaws.com", "us-east-2"),
            ("https://s3-fips.dualstack.us-east-2.amazonaws.com", "us-east-2"),
            ("https://s3-us-west-1.amazonaws.com:443/", "us-west-1"),
        ] {
            assert_eq!(region_of(S3Provider::BackblazeB2, endpoint), named(region), "{endpoint}");
            assert_eq!(region_of(S3Provider::AmazonS3, endpoint), named(region), "{endpoint}");
        }
    }

    #[test]
    fn an_endpoint_off_the_pattern_names_none_and_other_providers_type_theirs() {
        for endpoint in [
            "",
            "https://s3.amazonaws.com",
            "https://s3.backblazeb2.com",
            "https://s3.a.b.backblazeb2.com",
            "https://s3.eu_west.amazonaws.com",
            "https://bucket.example.com",
            "https://s3.eu-central-003.backblazeb2.com.example.com",
        ] {
            assert_eq!(
                region_of(S3Provider::BackblazeB2, endpoint),
                EndpointRegion::Unnamed,
                "{endpoint}"
            );
        }
        let r2 = "https://abc.r2.cloudflarestorage.com";
        assert_eq!(region_of(S3Provider::CloudflareR2, r2), named("auto"));
        assert_eq!(region_of(S3Provider::MinIo, "http://127.0.0.1:9000"), EndpointRegion::Typed);
        assert_eq!(
            region_of(S3Provider::Other, "s3.us-west-004.backblazeb2.com"),
            EndpointRegion::Typed
        );
    }
}
