//! Requests the target contract does not make, for what the live check wants to see of B2
//! itself: the versions a bucket keeps of an object, and what the key may do
//! (`b2_authorize_account`).
//!
//! Signed as the S3 target signs (`rusty-s3`, a presigned URL) and sent by an agent set up like
//! the target's: `https` only, no proxy, no redirect, certificates checked by Windows.
//!
//! # No secret in a text
//! A reply gives its status, its S3 error code and the service's message. B2's message for a
//! bad signature may name the key id, so every text of this module is shown through
//! `Live::say`, which holds it against both keys first. A `ureq` error is never formatted: its
//! text can hold the signed URL. The answer of `b2_authorize_account` holds a token; only the
//! fields of [`Account`] are taken from it.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bsp_cloud::secret::{S3Keys, Secret};
use bsp_cloud::settings::{Addressing, S3Target as S3Settings};
use rusty_s3::actions::{DeleteObject, GetObject};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use serde_json::Value;
use ureq::http::Request;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, SendBody};

/// B2's native API, for the one call that tells where the S3 endpoint is \[docs:
/// `b2_authorize_account`, version 4, the one whose answer has `allowed.buckets`\].
const AUTHORIZE: &str = "https://api.backblazeb2.com/b2api/v4/b2_authorize_account";
const SIGNED_FOR: Duration = Duration::from_secs(600);
/// Pages a listing reads at most (our own; a run stores a few dozen objects).
const MAX_PAGES: usize = 20;

/// What `b2_authorize_account` says about the key: names only.
pub struct Account {
    pub s3_api_url: String,
    /// The buckets the key is held to; empty for a key of every bucket.
    pub buckets: Vec<String>,
    pub capabilities: Vec<String>,
    pub name_prefix: Option<String>,
    pub min_part: Option<u64>,
    pub recommended_part: Option<u64>,
}

/// Asks B2 what the key is for and where its S3 endpoint is.
pub fn authorize(keys: &S3Keys) -> Result<Account, String> {
    let pair = Secret::new(format!("{}:{}", keys.access_key_id(), keys.secret_key()));
    let basic = Secret::new(format!("Basic {}", BASE64.encode(pair.expose())));
    super::spend(0, 0, 1);
    let mut response = agent()
        .get(AUTHORIZE)
        .header("authorization", basic.expose())
        .call()
        .map_err(|_| "b2_authorize_account: no answer".to_owned())?;
    let status = response.status().as_u16();
    let text = Secret::new(
        response
            .body_mut()
            .read_to_string()
            .map_err(|_| "b2_authorize_account: the answer broke off".to_owned())?,
    );
    let answer: Value = serde_json::from_str(text.expose())
        .map_err(|_| format!("b2_authorize_account: HTTP {status}, not JSON"))?;
    if status != 200 {
        let code: String = answer["code"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            .take(48)
            .collect();
        return Err(format!("b2_authorize_account: HTTP {status} ({code})"));
    }
    let storage = &answer["apiInfo"]["storageApi"];
    // Version 4 groups the key's limits under `allowed`; older answers had them beside it.
    let allowed = if storage["allowed"].is_object() { &storage["allowed"] } else { storage };
    let names = |list: &Value, field: Option<&str>| -> Vec<String> {
        let items = list.as_array().map(Vec::as_slice).unwrap_or_default();
        let name =
            |item: &Value| field.map_or(item, |field| &item[field]).as_str().map(str::to_owned);
        items.iter().map(|item| name(item).unwrap_or_else(|| "(no name)".to_owned())).collect()
    };
    let mut buckets = names(&allowed["buckets"], Some("name"));
    buckets.extend(allowed["bucketName"].as_str().map(str::to_owned));
    Ok(Account {
        s3_api_url: storage["s3ApiUrl"]
            .as_str()
            .ok_or("b2_authorize_account: the answer names no s3ApiUrl")?
            .to_owned(),
        buckets,
        capabilities: names(&allowed["capabilities"], None),
        name_prefix: allowed["namePrefix"].as_str().map(str::to_owned),
        min_part: storage["absoluteMinimumPartSize"].as_u64(),
        recommended_part: storage["recommendedPartSize"].as_u64(),
    })
}

/// What B2 answered to a raw request.
pub struct Reply {
    /// 0 when no answer came.
    pub status: u16,
    body: String,
}

impl Reply {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The status with the S3 error code and the start of the service's message.
    pub fn outcome(&self) -> String {
        if self.status == 0 {
            return "no answer".to_owned();
        }
        let code = field(&self.body, "Code").unwrap_or_default();
        let message: String =
            field(&self.body, "Message").unwrap_or_default().chars().take(160).collect();
        match (code.is_empty(), message.is_empty()) {
            (true, _) => format!("HTTP {}", self.status),
            (false, true) => format!("HTTP {} {code}", self.status),
            (false, false) => format!("HTTP {} {code}: {message}", self.status),
        }
    }
}

/// One stored version of an object, or the marker a delete by name leaves.
pub struct Version {
    pub key: String,
    pub id: String,
    pub marker: bool,
    pub size: u64,
}

/// The bucket of the live check, for raw requests (module doc).
pub struct Raw {
    agent: Agent,
    bucket: Bucket,
    credentials: Credentials,
}

impl Raw {
    pub fn new(place: &S3Settings, keys: &S3Keys) -> Self {
        let style = match place.addressing {
            Addressing::Path => UrlStyle::Path,
            Addressing::VirtualHost => UrlStyle::VirtualHost,
        };
        let url = place.endpoint.parse().expect("the endpoint B2 named is a URL");
        let bucket = Bucket::new(url, style, place.bucket.clone(), place.region.clone())
            .expect("the endpoint and the bucket make a URL");
        let credentials = Credentials::new(keys.access_key_id(), keys.secret_key());
        Self { agent: agent(), bucket, credentials }
    }

    /// `DeleteObject` of one version: the bytes are gone, no marker is left.
    pub fn delete_version(&self, key: &str, id: &str) -> Reply {
        let mut action = DeleteObject::new(&self.bucket, Some(&self.credentials), key);
        action.query_mut().insert("versionId", id);
        self.send(&action)
    }

    /// `ListObjectVersions` under `prefix`, every page: a signed GET on the bucket with the
    /// query `versions`, as the target lists unfinished uploads.
    pub fn versions(&self, prefix: &str) -> Result<Vec<Version>, String> {
        let mut versions = Vec::new();
        let mut markers: Option<(String, String)> = None;
        for _page in 0..MAX_PAGES {
            let mut action = GetObject::new(&self.bucket, Some(&self.credentials), "");
            let query = action.query_mut();
            query.insert("versions", "");
            query.insert("prefix", prefix);
            if let Some((key, id)) = &markers {
                query.insert("key-marker", key.as_str());
                query.insert("version-id-marker", id.as_str());
            }
            let reply = self.send(&action);
            if !reply.ok() || !reply.body.contains("<ListVersionsResult") {
                return Err(format!("listing the versions: {}", reply.outcome()));
            }
            for (tag, marker) in [("Version", false), ("DeleteMarker", true)] {
                versions.extend(elements(&reply.body, tag).filter_map(|entry| {
                    Some(Version {
                        key: field(entry, "Key")?,
                        id: field(entry, "VersionId")?,
                        marker,
                        size: field(entry, "Size").and_then(|size| size.parse().ok()).unwrap_or(0),
                    })
                }));
            }
            if field(&reply.body, "IsTruncated").as_deref() != Some("true") {
                return Ok(versions);
            }
            let next = |tag| field(&reply.body, tag).unwrap_or_default();
            markers = Some((next("NextKeyMarker"), next("NextVersionIdMarker")));
        }
        Err(format!("listing the versions: more than {MAX_PAGES} pages"))
    }

    fn send<'a, A: S3Action<'a>>(&self, action: &A) -> Reply {
        let url = String::from(action.sign(SIGNED_FOR));
        let request = Request::builder().method(A::METHOD.to_str()).uri(url);
        super::spend(0, 0, 1);
        let response = self.agent.run(request.body(SendBody::none()).expect("a request of names"));
        let Ok(response) = response else {
            return Reply { status: 0, body: String::new() };
        };
        let (head, mut body) = response.into_parts();
        let body =
            body.with_config().limit(4 << 20).lossy_utf8(true).read_to_string().unwrap_or_default();
        Reply { status: head.status.as_u16(), body }
    }
}

/// An agent set up as the S3 target's (module doc).
fn agent() -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    let config = Agent::config_builder()
        .http_status_as_error(false)
        .https_only(true)
        .proxy(None)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent("Backspin")
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(60)))
        .build();
    Agent::new_with_config(config)
}

/// The raw text of every `<tag>…</tag>` in `xml`, in order.
fn elements<'a>(xml: &'a str, tag: &str) -> impl Iterator<Item = &'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut rest = xml;
    std::iter::from_fn(move || {
        let (_, after_open) = rest.split_once(&open)?;
        let (inner, after_close) = after_open.split_once(&close)?;
        rest = after_close;
        Some(inner)
    })
}

/// The text of the first `<tag>` in `xml`. The names this check stores need no entities.
fn field(xml: &str, tag: &str) -> Option<String> {
    elements(xml, tag).next().map(|text| text.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_is_read_by_its_tags() {
        let body =
            "<Error><Code>InvalidArgument</Code><Message> Unsupported header </Message></Error>";
        let reply = Reply { status: 400, body: body.to_owned() };
        assert_eq!(reply.outcome(), "HTTP 400 InvalidArgument: Unsupported header");
        let listing = "<Version><Key>a</Key><VersionId>1</VersionId><Size>7</Size></Version>";
        assert_eq!(elements(listing, "Version").count(), 1);
        assert_eq!(field(listing, "VersionId").as_deref(), Some("1"));
    }
}
