//! Provider presets (`super`, module doc): how a provider's fields read and how it names the
//! bucket. A preset fills nothing; the fields decide (`bsp_cloud::settings::S3Target::provider`).
//!
//! The endpoint is the input: the user copies it from the provider's console, and for Amazon
//! S3, Backblaze B2 and Cloudflare R2 the region follows from it
//! (`bsp_cloud::target::s3::endpoint`), so the form has no Region row for them. `MinIO` and any
//! other S3-compatible store have no pattern and keep an optional Region row. The endpoint's
//! hint shows each provider's pattern: Amazon S3 `s3.<region>.amazonaws.com` with the bucket in
//! the host name, Backblaze B2 `s3.<region>.backblazeb2.com`, Cloudflare R2
//! `<account id>.r2.cloudflarestorage.com` `[docs: each provider's S3 API page]`.

use bsp_cloud::settings::{Addressing, S3Provider};
use bsp_cloud::target::s3::endpoint::{EndpointRegion, region_of};

/// The options of the provider dropdown, in its order.
pub(super) const PROVIDERS: [S3Provider; 5] = [
    S3Provider::AmazonS3,
    S3Provider::BackblazeB2,
    S3Provider::CloudflareR2,
    S3Provider::MinIo,
    S3Provider::Other,
];

/// What the missing line says for an endpoint of a provider with a pattern that names no region.
pub(super) const NO_REGION: &str = "This endpoint names no region.";

/// The dropdown's words for `provider`.
pub(super) const fn label(provider: S3Provider) -> &'static str {
    match provider {
        S3Provider::AmazonS3 => "Amazon S3",
        S3Provider::BackblazeB2 => "Backblaze B2",
        S3Provider::CloudflareR2 => "Cloudflare R2",
        S3Provider::MinIo => "MinIO",
        S3Provider::Other => "Other S3-compatible",
    }
}

/// How a provider's fields read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Preset {
    /// The endpoint's hint while the field is empty: the provider's pattern.
    pub(super) endpoint_hint: &'static str,
    /// The line under the Endpoint row, for a provider whose endpoint names the region.
    pub(super) endpoint_note: Option<&'static str>,
    pub(super) addressing: Addressing,
}

pub(super) const fn preset(provider: S3Provider) -> Preset {
    const READ: Option<&str> = Some("The region is read from it.");
    match provider {
        S3Provider::AmazonS3 => Preset {
            endpoint_hint: "s3.us-east-1.amazonaws.com",
            endpoint_note: READ,
            addressing: Addressing::VirtualHost,
        },
        S3Provider::BackblazeB2 => Preset {
            endpoint_hint: "s3.eu-central-003.backblazeb2.com",
            endpoint_note: READ,
            addressing: Addressing::Path,
        },
        S3Provider::CloudflareR2 => Preset {
            endpoint_hint: "<account id>.r2.cloudflarestorage.com",
            endpoint_note: None,
            addressing: Addressing::Path,
        },
        S3Provider::MinIo => Preset {
            endpoint_hint: "http://127.0.0.1:9000",
            endpoint_note: None,
            addressing: Addressing::Path,
        },
        S3Provider::Other => Preset {
            endpoint_hint: "s3.example.com",
            endpoint_note: None,
            addressing: Addressing::Path,
        },
    }
}

/// The fields of the form that say where the bucket is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) provider: Option<S3Provider>,
    pub(super) endpoint: String,
    /// What the user typed in the Region row; read only for a provider without a pattern.
    pub(super) region: String,
}

impl Place {
    fn provider(&self) -> S3Provider {
        self.provider.unwrap_or(S3Provider::Other)
    }

    /// Whether the form shows the Region row: only for a provider without a pattern.
    pub(super) fn asks_region(&self) -> bool {
        region_of(self.provider(), "") == EndpointRegion::Typed
    }

    /// The region a save writes: the endpoint's, or the typed one for a provider without a
    /// pattern; [`NO_REGION`] for an endpoint off its provider's pattern.
    pub(super) fn region(&self) -> Result<String, &'static str> {
        match region_of(self.provider(), &self.endpoint) {
            EndpointRegion::Named(region) => Ok(region),
            EndpointRegion::Typed => Ok(self.region.trim().to_owned()),
            EndpointRegion::Unnamed => Err(NO_REGION),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(provider: S3Provider, endpoint: &str, region: &str) -> Place {
        Place { provider: Some(provider), endpoint: endpoint.to_owned(), region: region.to_owned() }
    }

    #[test]
    fn the_region_comes_from_the_endpoint_or_the_row_of_a_provider_without_a_pattern() {
        let b2 = place(S3Provider::BackblazeB2, "s3.eu-central-003.backblazeb2.com", "ignored");
        assert_eq!((b2.asks_region(), b2.region()), (false, Ok("eu-central-003".to_owned())));
        let aws = place(S3Provider::AmazonS3, "https://s3.amazonaws.com", "us-east-1");
        assert_eq!(aws.region(), Err(NO_REGION), "no wrong region is saved");
        let r2 = place(S3Provider::CloudflareR2, "abc.r2.cloudflarestorage.com", "");
        assert_eq!((r2.asks_region(), r2.region()), (false, Ok("auto".to_owned())));
        let minio = place(S3Provider::MinIo, "http://127.0.0.1:9000", " eu-1 ");
        assert_eq!((minio.asks_region(), minio.region()), (true, Ok("eu-1".to_owned())));
        let other = place(S3Provider::Other, "s3.example.com", "");
        assert_eq!(other.region(), Ok(String::new()), "empty is signed for us-east-1");
        assert_eq!(PROVIDERS.map(label).len(), S3Provider::ALL.len());
        let notes = PROVIDERS.map(|provider| preset(provider).endpoint_note.is_some());
        assert_eq!(notes, [true, true, false, false, false], "the endpoint names the region");
    }
}
