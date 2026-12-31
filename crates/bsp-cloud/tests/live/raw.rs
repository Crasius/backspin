//! Requests the target contract does not make, for what the live check wants to see of B2
//! itself: the versions a bucket keeps of an object, a delete that hides one, a copy within the store, and
//! what the key may do (`b2_authorize_account`).
//!
//! Signed as the S3 target signs (`rusty-s3`, a presigned URL) and sent by an agent set up like
//! the target's (`super::budget`): `https` only but on this PC's loopback, where the check is tried out, no
//! proxy, no redirect, certificates checked by Windows.
//!
//! # No secret in a text
//! A reply gives its status, its S3 error code and the service's message. B2's message for a
//! bad signature may name the key id, so every text of this module is shown through
//! `Live::say`, which holds it against both keys first. A `ureq` error is never formatted: its
//! text can hold the signed URL. The answer of `b2_authorize_account` holds a token; only the
//! fields of [`Account`] are taken from it.

use std::fmt::Write as _;
use std::ops::Range;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bsp_cloud::secret::{S3Keys, Secret};
use bsp_cloud::settings::{Addressing, S3Target as S3Settings};
use rusty_s3::actions::{DeleteObject, GetObject, PutObject, UploadPart};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use serde_json::Value;
use ureq::http::Request;
use ureq::{Agent, SendBody};

use super::budget::agent;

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
    let mut response = agent(true)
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

    /// The `ETag` in the answer to a copy.
    pub fn etag(&self) -> Option<String> {
        field(&self.body, "ETag")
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

/// What lies outside a folder ([`Raw::outside`]). A marker has no bytes.
#[derive(Default)]
pub struct Outside {
    pub versions: usize,
    pub bytes: u64,
    pub markers: usize,
}

/// What a copy within the store is made of ([`Raw::copy`]).
pub struct Copying<'a> {
    /// The source's full name in the same bucket, and which version of it.
    pub from: &'a str,
    pub version: Option<&'a str>,
    /// Only while the source has this `ETag`.
    pub only_if: Option<&'a str>,
    /// Which of its bytes a part is made of.
    pub range: Option<Range<usize>>,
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
        Self { agent: agent(is_far(&place.endpoint)), bucket, credentials }
    }

    /// `DeleteObject` of one version: the bytes are gone, no marker is left.
    pub fn delete_version(&self, key: &str, id: &str) -> Reply {
        let mut action = DeleteObject::new(&self.bucket, Some(&self.credentials), key);
        action.query_mut().insert("versionId", id);
        self.send(&action)
    }

    /// `DeleteObject` by the name alone, as a program does that knows of no versions: it hides the newest.
    pub fn hide(&self, key: &str) -> Reply {
        self.send(&DeleteObject::new(&self.bucket, Some(&self.credentials), key))
    }

    /// `CopyObject` to `to`, or `UploadPartCopy` as the numbered part of an upload there.
    pub fn copy(&self, own: &Copying<'_>, to: &str, part: Option<(&str, u16)>) -> Reply {
        let version = own.version.map(|own| format!("?versionId={}", encoded(own)));
        let from = encoded(own.from);
        let source = format!("{}/{from}{}", self.bucket.name(), version.unwrap_or_default());
        let mut headers = vec![("x-amz-copy-source", source)];
        headers.extend(own.only_if.map(|etag| ("x-amz-copy-source-if-match", etag.to_owned())));
        let range = own.range.as_ref().map(|own| format!("bytes={}-{}", own.start, own.end - 1));
        headers.extend(range.map(|range| ("x-amz-copy-source-range", range)));
        let credentials = Some(&self.credentials);
        if let Some((upload, number)) = part {
            let action = UploadPart::new(&self.bucket, credentials, to, number, upload);
            return self.send_with(action, &headers);
        }
        self.send_with(PutObject::new(&self.bucket, credentials, to), &headers)
    }

    /// `ListObjectVersions` under `prefix`, every page: a signed GET on the bucket with the
    /// query `versions`, as the target lists unfinished uploads.
    pub fn versions(&self, prefix: &str) -> Result<Vec<Version>, String> {
        let mut versions = Vec::new();
        let is_all = self.pages(prefix, |page| {
            for (tag, marker) in [("Version", false), ("DeleteMarker", true)] {
                versions.extend(elements(page, tag).filter_map(|entry| {
                    Some(Version {
                        key: field(entry, "Key")?,
                        id: field(entry, "VersionId")?,
                        marker,
                        size: field(entry, "Size").and_then(|size| size.parse().ok()).unwrap_or(0),
                    })
                }));
            }
        })?;
        let too_many = || format!("listing the versions: more than {MAX_PAGES} pages");
        is_all.then_some(versions).ok_or_else(too_many)
    }

    /// What the bucket has outside the folder `own`, and whether that is all: nothing but the counts leaves
    /// this function.
    pub fn outside(&self, own: &str) -> Result<(Outside, bool), String> {
        let (own, mut there) = (format!("{own}/"), Outside::default());
        let is_theirs = |entry: &&str| field(entry, "Key").is_none_or(|key| !key.starts_with(&own));
        let is_all = self.pages("", |page| {
            for entry in elements(page, "Version").filter(is_theirs) {
                there.versions += 1;
                there.bytes += field(entry, "Size").and_then(|own| own.parse().ok()).unwrap_or(0);
            }
            there.markers += elements(page, "DeleteMarker").filter(is_theirs).count();
        })?;
        Ok((there, is_all))
    }

    /// Hands the pages of the versions under `prefix` to `each`; whether [`MAX_PAGES`] were enough.
    fn pages(&self, prefix: &str, mut each: impl FnMut(&str)) -> Result<bool, String> {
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
            each(&reply.body);
            if field(&reply.body, "IsTruncated").as_deref() != Some("true") {
                return Ok(true);
            }
            let next = |tag| field(&reply.body, tag).unwrap_or_default();
            markers = Some((next("NextKeyMarker"), next("NextVersionIdMarker")));
        }
        Ok(false)
    }

    fn send<'a, A: S3Action<'a>>(&self, action: &A) -> Reply {
        let request = Request::builder().method(A::METHOD.to_str()).uri(signed(action));
        self.run(request.body(SendBody::none()).expect("a request of names"))
    }

    /// The same without a body and with `headers`, which are signed too.
    fn send_with<'a, A: S3Action<'a>>(
        &self,
        mut action: A,
        headers: &'a [(&'static str, String)],
    ) -> Reply {
        for (name, value) in headers {
            action.headers_mut().insert(*name, value.as_str());
        }
        let mut request = Request::builder().method(A::METHOD.to_str()).uri(signed(&action));
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        let request = request.header("content-length", 0);
        let mut nothing = std::io::empty();
        self.run(request.body(SendBody::from_reader(&mut nothing)).expect("a request of names"))
    }

    fn run(&self, request: Request<SendBody<'_>>) -> Reply {
        let response = self.agent.run(request);
        let Ok(response) = response else {
            return Reply { status: 0, body: String::new() };
        };
        let (head, mut body) = response.into_parts();
        let body =
            body.with_config().limit(4 << 20).lossy_utf8(true).read_to_string().unwrap_or_default();
        Reply { status: head.status.as_u16(), body }
    }
}

/// Its address, signed. It never leaves this module: the signature is good for [`SIGNED_FOR`].
fn signed<'a, A: S3Action<'a>>(action: &A) -> String {
    String::from(action.sign(SIGNED_FOR))
}

/// `name` as an address has it: every byte but letters, digits, `-`, `_`, `.`, `~` and `/` by its number.
fn encoded(name: &str) -> String {
    let mut own = String::with_capacity(name.len());
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~/".contains(&byte) {
            own.push(char::from(byte));
        } else {
            write!(own, "%{byte:02X}").expect("a text takes a text");
        }
    }
    own
}

/// Whether `endpoint` is past this PC's loopback.
pub fn is_far(endpoint: &str) -> bool {
    !endpoint.starts_with("http://127.0.0.1:")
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

/// The text of the first `<tag>` in `xml`, without entities: an object with `&` in its name is deleted under
/// that name, and a service that is asked for another one says that it is gone.
fn field(xml: &str, tag: &str) -> Option<String> {
    let plain =
        [("lt", "<"), ("gt", ">"), ("quot", "\""), ("#34", "\""), ("apos", "'"), ("#39", "'")];
    let plain = plain.into_iter().chain([("amp", "&")]);
    let text = elements(xml, tag).next()?.trim().to_owned();
    Some(plain.fold(text, |text, (name, own)| text.replace(&format!("&{name};"), own)))
}
