//! The calls of Backspin Cloud. Each goes out with the token of the user's sign-in, which the app
//! keeps, renews and puts in: the add-on only names it ([`sign_in`]).
//!
//! The service tells its refusals apart by the problem's `type`, not by the status. What follows
//! from one is the kind of the error; no text of an error holds an address the service signed.

use backspin::http::Request;
use backspin::prelude::*;
use backspin::storage::{
    Begin, Begun, HeldPart, ObjectAddress, PartAddress, ReadAddress, SignIn, Stored,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The service.
pub const HOST: &str = "cloud.backspin-clips.com";
/// The stores in the EU that may hold a clip. The service says with each address which one it is.
pub const STORES: [&str; 6] = [
    "s3.eu-central-003.backblazeb2.com",
    "fsn1.your-objectstorage.com",
    "nbg1.your-objectstorage.com",
    "hel1.your-objectstorage.com",
    "3cb3298304803a2f049fc2786d531a04.eu.r2.cloudflarestorage.com",
    "media.backspin-clips.com",
];
/// The front of every problem type; what stands after its last slash is the refusal's name.
const PROBLEM: &str = "tag:northbyte.sh,2026:";
/// The least a part but the last may have.
const LEAST_PART: u64 = 5 * 1024 * 1024;
/// How long the addresses hold: the service signs them for an hour and for a quarter of one.
const PART_HOLDS: Span = mins(50);
const READ_HOLDS: Span = mins(14);

/// The token of the sign-in.
pub fn token() -> Secret {
    Secret::named("account")
}

/// How the user signs in.
pub fn sign_in() -> SignIn {
    let at = |path: &str| format!("https://{HOST}/connect/{path}");
    SignIn {
        page: at("authorize"),
        tokens: at("token"),
        ends: at("revoke"),
        client: "backspin-desktop".to_owned(),
        scope: "offline_access".to_owned(),
        ..SignIn::default()
    }
}

/// Who is signed in, and the plan.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub email: String,
    pub plan: Option<Plan>,
    #[serde(rename = "accountPage")]
    pub page: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub gigabytes: u64,
    /// `Active`, `PaymentFailed` (it still runs) or `Ended`.
    pub status: String,
    /// Whether it includes public links.
    #[serde(default)]
    pub can_share: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Room {
    /// The stored files and the uploads that have not finished.
    pub used_bytes: u64,
    /// None without a running plan.
    pub limit_bytes: Option<u64>,
    /// When the clips are deleted because the plan ended.
    pub deletion_at: Option<String>,
}

pub async fn account() -> Result<Account> {
    ask(http::get(at("account"))).await
}

pub async fn room() -> Result<Room> {
    ask(http::get(at("storage"))).await
}

pub async fn begin(file: &Begin) -> Result<Begun> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Started {
        id: String,
        part_count: u32,
    }
    let part = file.part_bytes.max(LEAST_PART);
    let asked = json!({ "name": file.name, "size": file.bytes, "partSize": part });
    let started: Started = ask(http::post(at("storage/uploads")).json(&asked)).await?;
    Ok(Begun { upload: started.id, parts: started.part_count })
}

pub async fn held(upload: &str) -> Result<Vec<HeldPart>> {
    #[derive(Deserialize)]
    struct Part {
        #[serde(rename = "partNumber")]
        number: u32,
        size: u64,
        etag: String,
    }
    #[derive(Deserialize)]
    struct Parts {
        parts: Vec<Part>,
    }
    let list: Parts = ask(http::get(of_upload(upload, "/parts")?)).await?;
    let part = |own: Part| HeldPart { number: own.number, bytes: own.size, etag: own.etag };
    Ok(list.parts.into_iter().map(part).collect())
}

pub async fn parts(upload: &str, numbers: &[u32]) -> Result<Vec<PartAddress>> {
    #[derive(Deserialize)]
    struct Part {
        #[serde(rename = "partNumber")]
        number: u32,
        length: u64,
        url: String,
    }
    #[derive(Deserialize)]
    struct Parts {
        parts: Vec<Part>,
    }
    let asked = json!({ "partNumbers": numbers });
    let list: Parts = ask(http::post(of_upload(upload, "/part-urls")?).json(&asked)).await?;
    let part = |own: Part| PartAddress {
        number: own.number,
        bytes: own.length,
        url: own.url,
        holds: PART_HOLDS,
    };
    Ok(list.parts.into_iter().map(part).collect())
}

/// A stored file as the service lists it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Object {
    id: String,
    name: String,
    size: u64,
    etag: String,
}

impl From<Object> for Stored {
    fn from(own: Object) -> Self {
        Self { object: own.id, name: own.name, bytes: own.size, etag: own.etag, at: 0 }
    }
}

pub async fn finish(upload: &str) -> Result<Stored> {
    ask::<Object>(http::post(of_upload(upload, "/complete")?)).await.map(Stored::from)
}

pub async fn give_up(upload: &str) -> Result {
    ask(http::delete(of_upload(upload, "")?)).await
}

/// The uploads whose time ran out.
pub async fn ended() -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Upload {
        id: String,
        ended: bool,
    }
    #[derive(Deserialize)]
    struct Uploads {
        uploads: Vec<Upload>,
    }
    let list: Uploads = ask(http::get(at("storage/uploads"))).await?;
    Ok(list.uploads.into_iter().filter(|own| own.ended).map(|own| own.id).collect())
}

pub async fn read(object: &str) -> Result<ReadAddress> {
    #[derive(Deserialize)]
    struct Address {
        url: String,
        size: u64,
        etag: String,
    }
    let own: Address = ask(http::get(of_object(object, "/read-url")?)).await?;
    Ok(ReadAddress { url: own.url, bytes: own.size, etag: own.etag, holds: READ_HOLDS })
}

/// Where many small files are read from; the service leaves the larger ones out.
pub async fn reads(objects: &[String]) -> Result<Vec<ObjectAddress>> {
    #[derive(Deserialize)]
    struct Address {
        id: String,
        url: String,
        size: u64,
    }
    #[derive(Deserialize)]
    struct Addresses {
        objects: Vec<Address>,
    }
    let asked = json!({ "ids": objects });
    let list: Addresses = ask(http::post(at("storage/read-urls")).json(&asked)).await?;
    let address = |own: Address| ObjectAddress {
        object: own.id,
        address: ReadAddress {
            url: own.url,
            bytes: own.size,
            holds: READ_HOLDS,
            ..ReadAddress::default()
        },
    };
    Ok(list.objects.into_iter().map(address).collect())
}

pub async fn list() -> Result<Vec<Stored>> {
    #[derive(Deserialize)]
    struct Page {
        objects: Vec<Object>,
        next: Option<String>,
    }
    let mut all = Vec::new();
    let mut address = at("storage/objects");
    loop {
        let page: Page = ask(http::get(address)).await?;
        all.extend(page.objects.into_iter().map(Stored::from));
        let Some(next) = page.next else { return Ok(all) };
        address = format!("{}?after={}", at("storage/objects"), id(&next)?);
    }
}

pub async fn delete(object: &str) -> Result {
    ask(http::delete(of_object(object, "")?)).await
}

/// A link of the account, as the list of them names it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub id: String,
    /// The file it plays.
    #[serde(rename = "objectId")]
    pub video: String,
    pub url: String,
    #[serde(default, rename = "blocked")]
    pub is_blocked: bool,
}

/// A link the service just made or changed.
#[derive(Deserialize)]
pub struct Shared {
    pub id: String,
    pub url: String,
}

pub async fn shares() -> Result<Vec<Share>> {
    #[derive(Deserialize)]
    struct Shares {
        shares: Vec<Share>,
    }
    let list: Shares = ask(http::get(at("shares"))).await?;
    Ok(list.shares)
}

/// Makes the link that `page` describes, or gives the one of the same file its words.
pub async fn share(page: Value) -> Result<Shared> {
    let shared: Shared = ask(http::post(at("shares")).json(&page)).await?;
    // The clipboard gets a page of the service and nothing else.
    if !is_own_page(&shared.url) {
        return Err(Error::new("Backspin Cloud answered with a link that is not its own"));
    }
    Ok(shared)
}

/// Ends the link; what it played stays.
pub async fn unshare(share: &str) -> Result {
    ask(http::delete(at(&format!("shares/{}", id(share)?)))).await
}

/// Whether `address` is a page of the service itself.
pub fn is_own_page(address: &str) -> bool {
    address
        .strip_prefix("https://")
        .and_then(|own| own.strip_prefix(HOST)?.strip_prefix('/'))
        .is_some()
}

fn at(path: &str) -> String {
    format!("https://{HOST}/api/v1/{path}")
}

fn of_upload(upload: &str, what: &str) -> Result<String> {
    Ok(at(&format!("storage/uploads/{}{what}", id(upload)?)))
}

fn of_object(object: &str, what: &str) -> Result<String> {
    Ok(at(&format!("storage/objects/{}{what}", id(object)?)))
}

/// `id` as part of an address: an id of the service and nothing that could name another path. A
/// clip's file beside it says it, and anyone can write one.
fn id(id: &str) -> Result<&str> {
    let is_id = id.len() == 36 && id.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-');
    is_id.then_some(id).ok_or_else(|| Error::of(FaultKind::Missing, "There is no such clip"))
}

/// Sends `request` with the user's token; an empty answer reads as nothing.
async fn ask<T: DeserializeOwned>(request: Request) -> Result<T> {
    let answer = request.secret_header("Authorization", "Bearer ", &token()).any_status().await?;
    if answer.status() >= 300 {
        return Err(refusal(answer.status(), &answer.text()));
    }
    let value = match answer.bytes() {
        [] => Value::Null,
        bytes => serde_json::from_slice(bytes)?,
    };
    serde_json::from_value(value).context("Backspin Cloud answered something else than expected")
}

/// What a refusal means, and how it reads.
fn refusal(status: u16, body: &str) -> Error {
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    let known = body["type"].as_str().and_then(|own| own.strip_prefix(PROBLEM)).unwrap_or("");
    let name = known.rsplit('/').next().unwrap_or_default();
    let (kind, why) = match (name, status) {
        ("not-enough-space", _) => (FaultKind::Full, "Your storage is full"),
        ("no-plan", _) => (FaultKind::NotAllowed, "No plan runs"),
        ("sharing-not-allowed", _) => {
            (FaultKind::NotAllowed, "Your plan does not include sharing links")
        }
        ("upload-expired" | "parts-missing" | "parts-mismatch" | "upload-discarded", _) => {
            (FaultKind::Missing, "The upload is not there any more")
        }
        ("store-refused", _) => (FaultKind::Failed, "The storage refused it"),
        (
            "too-many-requests" | "too-many-uploads" | "store-busy" | "store-unavailable"
            | "unavailable",
            _,
        )
        | (_, 408 | 429 | 500..) => (FaultKind::Busy, "Backspin Cloud is busy"),
        (_, 401) => (FaultKind::NotAllowed, "Sign in to Backspin Cloud again"),
        (_, 404) => (FaultKind::Missing, "It is not in Backspin Cloud"),
        _ => (FaultKind::Failed, "Backspin Cloud refused it"),
    };
    Error::of(kind, why)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The type decides, not the status; an answer without a known type goes by its status.
    #[test]
    fn a_refusal_is_told_by_its_type() {
        let typed = |name: &str| format!(r#"{{"type":"{PROBLEM}storage/{name}"}}"#);
        for (status, body, kind) in [
            (409, typed("not-enough-space"), FaultKind::Full),
            (409, typed("parts-missing"), FaultKind::Missing),
            (403, typed("no-plan"), FaultKind::NotAllowed),
            (502, typed("store-refused"), FaultKind::Failed),
            (502, "<html>".to_owned(), FaultKind::Busy),
            (404, String::new(), FaultKind::Missing),
            (400, "{}".to_owned(), FaultKind::Failed),
        ] {
            assert_eq!(refusal(status, &body).kind(), Some(kind), "{status} {body}");
        }
    }

    #[test]
    fn an_id_from_a_file_never_names_another_path() {
        assert!(id("0197f0aa-0000-7000-8000-000000000001").is_ok());
        assert!(id("../account").is_err() && id("").is_err());
    }
}
