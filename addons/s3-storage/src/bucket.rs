//! Where the bucket is ([`Bucket`]), and how a provider's fields read ([`Provider`]). A provider
//! fills nothing in; the fields decide.
//!
//! The endpoint is the input: the user copies it from the provider's console, and for Amazon S3,
//! Backblaze B2 and Cloudflare R2 the region follows from it, so the form has no Region row for
//! them. `MinIO` and any other S3-compatible store have no pattern and keep an optional one. The
//! endpoint's hint shows each provider's pattern.
//!
//! **The patterns.** Amazon S3: `s3.<region>.amazonaws.com`, `s3.dualstack.<region>`,
//! `s3-fips.<region>` and `s3-fips.dualstack.<region>` \[docs:
//! <https://docs.aws.amazon.com/general/latest/gr/s3.html>, the endpoint table\], and the dash form
//! `s3-<region>.amazonaws.com` \[docs:
//! <https://docs.aws.amazon.com/AmazonS3/latest/userguide/VirtualHosting.html>, "Some older Amazon
//! S3 Regions support endpoints that contain a dash"\]. Backblaze B2: `s3.<region>.backblazeb2.com`
//! \[docs: <https://www.backblaze.com/apidocs/introduction-to-the-s3-compatible-api>\]. Cloudflare
//! R2 is always signed for `auto`, whatever its host.

use backspin::prelude::*;
use backspin::storage::S3;
use serde::{Deserialize, Serialize};

/// The provider of a bucket.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Provider {
    AmazonS3,
    BackblazeB2,
    CloudflareR2,
    MinIo,
    #[default]
    Other,
}

impl Provider {
    /// In the order of the list on the page.
    pub const ALL: [Self; 5] =
        [Self::AmazonS3, Self::BackblazeB2, Self::CloudflareR2, Self::MinIo, Self::Other];

    /// In the list.
    pub fn label(self) -> &'static str {
        match self {
            Self::Other => t!("place.other_provider"),
            _ => self.name(),
        }
    }

    /// On a clip and in its menu, for a bucket the user gave no name.
    const fn name(self) -> &'static str {
        match self {
            Self::AmazonS3 => "Amazon S3",
            Self::BackblazeB2 => "Backblaze B2",
            Self::CloudflareR2 => "Cloudflare R2",
            Self::MinIo => "MinIO",
            Self::Other => "S3-compatible",
        }
    }

    /// The endpoint's hint while the field is empty: the provider's pattern.
    pub fn pattern(self) -> &'static str {
        match self {
            Self::AmazonS3 => "s3.us-east-1.amazonaws.com",
            Self::BackblazeB2 => "s3.eu-central-003.backblazeb2.com",
            Self::CloudflareR2 => t!("place.r2_endpoint"),
            Self::MinIo => "http://127.0.0.1:9000",
            Self::Other => "s3.example.com",
        }
    }

    /// Whether its endpoint names the region.
    pub const fn names_region(self) -> bool {
        matches!(self, Self::AmazonS3 | Self::BackblazeB2)
    }

    /// Whether the user types the region: only for a provider without a pattern.
    pub const fn asks_region(self) -> bool {
        matches!(self, Self::MinIo | Self::Other)
    }
}

/// The bucket as the user set it up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_field_names, reason = "what every such service calls it")]
pub struct Bucket {
    pub provider: Provider,
    /// The user's name for it; empty takes the provider's.
    pub name: String,
    /// `https://<host>`, without a slash at its end; empty while no bucket is set up.
    pub endpoint: String,
    /// Empty is `us-east-1`.
    pub region: String,
    pub bucket: String,
    /// The folder in the bucket, without slashes at its ends; empty is its top.
    pub folder: String,
    /// The bucket stands in front of the endpoint's name instead of behind it.
    pub is_in_host: bool,
    /// How much of the clips that play from there stays on this PC, in bytes; none is the app's own
    /// measure.
    pub cache: Option<u64>,
}

impl Default for Bucket {
    fn default() -> Self {
        Self {
            provider: Provider::default(),
            name: String::new(),
            endpoint: String::new(),
            region: String::new(),
            bucket: String::new(),
            folder: "backspin".to_owned(),
            is_in_host: false,
            cache: None,
        }
    }
}

impl Bucket {
    pub fn is_set_up(&self) -> bool {
        !self.endpoint.is_empty()
    }

    /// What the user reads on a clip.
    pub fn title(&self) -> String {
        if self.name.is_empty() { self.provider.name().to_owned() } else { self.name.clone() }
    }

    pub fn target(&self, key_id: &Secret, key: &Secret) -> S3 {
        S3 {
            endpoint: self.endpoint.clone(),
            region: self.region.clone(),
            bucket: self.bucket.clone(),
            folder: self.folder.clone(),
            is_bucket_in_host: self.is_in_host,
            key_id: key_id.name(),
            key: key.name(),
        }
    }

    /// As it is kept: without the spaces and slashes somebody typed around it, with the region its
    /// endpoint names. `None` for an endpoint off its provider's pattern.
    pub fn tidy(mut self) -> Option<Self> {
        self.region = self.signing_region()?;
        self.endpoint = with_scheme(&self.endpoint);
        self.bucket = self.bucket.trim().to_owned();
        self.folder = self.folder.trim().trim_matches('/').to_owned();
        Some(self)
    }

    /// The region requests are signed for; `None` for an endpoint that should name one and does not.
    fn signing_region(&self) -> Option<String> {
        match self.provider {
            Provider::CloudflareR2 => Some("auto".to_owned()),
            Provider::AmazonS3 | Provider::BackblazeB2 => region_in_host(&host_of(&self.endpoint)),
            Provider::MinIo | Provider::Other => Some(self.region.trim().to_owned()),
        }
    }
}

/// `endpoint` without spaces and trailing slashes, with `https://` in front when it names no scheme
/// and its scheme in lower case: consoles show the host alone. Empty stays empty.
fn with_scheme(endpoint: &str) -> String {
    let endpoint = endpoint.trim().trim_end_matches('/');
    match endpoint.split_once("://") {
        _ if endpoint.is_empty() => String::new(),
        Some((scheme, rest)) => format!("{}://{rest}", scheme.to_ascii_lowercase()),
        None => format!("https://{endpoint}"),
    }
}

/// The region `host` names by one of the patterns (module doc), in lower case.
fn region_in_host(host: &str) -> Option<String> {
    const AMAZON: &[&str] = &["s3.", "s3.dualstack.", "s3-fips.", "s3-fips.dualstack.", "s3-"];
    const B2: &[&str] = &["s3."];
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let (subdomain, prefixes) = if let Some(subdomain) = host.strip_suffix(".amazonaws.com") {
        (subdomain, AMAZON)
    } else {
        (host.strip_suffix(".backblazeb2.com")?, B2)
    };
    let mut candidates = prefixes.iter().filter_map(|prefix| subdomain.strip_prefix(prefix));
    candidates.find(|candidate| is_region(candidate)).map(str::to_owned)
}

/// Whether `text` reads like a region: a lower-case letter, then letters, digits and dashes.
fn is_region(text: &str) -> bool {
    let fits =
        |letter: char| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-';
    text.starts_with(|first: char| first.is_ascii_lowercase()) && text.chars().all(fits)
}

/// The host of `endpoint`: without its scheme, path and port.
fn host_of(endpoint: &str) -> String {
    let endpoint = endpoint.trim();
    let without_scheme = endpoint.split_once("://").map_or(endpoint, |(_, rest)| rest);
    let without_path = without_scheme.split(['/', '?', '#']).next().unwrap_or_default();
    let host_and_port = without_path.rsplit_once('@').map_or(without_path, |(_, host)| host);
    host_and_port.split(':').next().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(provider: Provider, endpoint: &str) -> Option<String> {
        let bucket = Bucket { provider, endpoint: endpoint.to_owned(), ..Bucket::default() };
        bucket.signing_region()
    }

    #[test]
    fn the_region_comes_from_the_endpoint_or_the_row_of_a_provider_without_a_pattern() {
        let place = |provider, endpoint: &str, region: &str| {
            let bucket = Bucket {
                provider,
                endpoint: endpoint.to_owned(),
                region: region.to_owned(),
                ..Bucket::default()
            };
            (provider.asks_region(), bucket.signing_region())
        };
        let b2 = place(Provider::BackblazeB2, "s3.eu-central-003.backblazeb2.com", "ignored");
        assert_eq!(b2, (false, Some("eu-central-003".to_owned())));
        let aws = place(Provider::AmazonS3, "https://s3.amazonaws.com", "us-east-1");
        assert_eq!(aws.1, None, "no wrong region is saved");
        let r2 = place(Provider::CloudflareR2, "abc.r2.cloudflarestorage.com", "");
        assert_eq!(r2, (false, Some("auto".to_owned())));
        let minio = place(Provider::MinIo, "http://127.0.0.1:9000", " eu-1 ");
        assert_eq!(minio, (true, Some("eu-1".to_owned())));
        let other = place(Provider::Other, "s3.example.com", "");
        assert_eq!(other.1, Some(String::new()), "empty is signed for us-east-1");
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
        for (endpoint, named) in [
            ("s3.eu-central-003.backblazeb2.com", "eu-central-003"),
            ("https://s3.us-west-004.backblazeb2.com/", "us-west-004"),
            ("HTTPS://S3.EU-CENTRAL-003.BackblazeB2.com", "eu-central-003"),
            ("https://s3.eu-central-1.amazonaws.com", "eu-central-1"),
            ("s3.dualstack.eu-west-1.amazonaws.com", "eu-west-1"),
            ("https://s3-fips.us-east-2.amazonaws.com", "us-east-2"),
            ("https://s3-fips.dualstack.us-east-2.amazonaws.com", "us-east-2"),
            ("https://s3-us-west-1.amazonaws.com:443/", "us-west-1"),
        ] {
            for provider in [Provider::BackblazeB2, Provider::AmazonS3] {
                assert_eq!(region(provider, endpoint).as_deref(), Some(named), "{endpoint}");
            }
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
            assert_eq!(region(Provider::BackblazeB2, endpoint), None, "{endpoint}");
        }
        let r2 = "https://abc.r2.cloudflarestorage.com";
        assert_eq!(region(Provider::CloudflareR2, r2).as_deref(), Some("auto"));
        let typed = region(Provider::Other, "s3.us-west-004.backblazeb2.com");
        assert_eq!(typed.as_deref(), Some(""));
    }
}
