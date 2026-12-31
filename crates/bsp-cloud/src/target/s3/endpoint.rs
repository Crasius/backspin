//! What an endpoint the user typed says: the URL with its scheme ([`with_scheme`]) and the
//! region its host names ([`region_in_host`]). The user copies the endpoint from the provider's
//! console, and the region follows from it; only a provider without a pattern needs one typed.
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn amazon_and_b2_hosts_name_their_region() {
        for (host, region) in [
            ("s3.eu-central-003.backblazeb2.com", "eu-central-003"),
            ("S3.EU-CENTRAL-003.BackblazeB2.com.", "eu-central-003"),
            ("s3.eu-central-1.amazonaws.com", "eu-central-1"),
            ("s3.dualstack.eu-west-1.amazonaws.com", "eu-west-1"),
            ("s3-fips.us-east-2.amazonaws.com", "us-east-2"),
            ("s3-fips.dualstack.us-east-2.amazonaws.com", "us-east-2"),
            ("s3-us-west-1.amazonaws.com", "us-west-1"),
        ] {
            assert_eq!(region_in_host(host).as_deref(), Some(region), "{host}");
        }
        for host in [
            "",
            "s3.amazonaws.com",
            "s3.backblazeb2.com",
            "s3.a.b.backblazeb2.com",
            "s3.eu_west.amazonaws.com",
            "bucket.example.com",
            "s3.eu-central-003.backblazeb2.com.example.com",
        ] {
            assert_eq!(region_in_host(host), None, "{host}");
        }
    }
}
