//! The calls of Backspin Cloud. Each goes out with the token of the user's sign-in, which the app
//! keeps, renews and puts in: the add-on only names it ([`sign_in`]).
//!
//! The service tells its refusals apart by the problem's `type`, not by the status. What follows
//! from one is the kind of the error; its text names the call and the reason ("Reading the account:
//! the service cannot do it now (HTTP 503)") and holds no address the service signed.

use backspin::http::{Reply, Request};
use backspin::prelude::*;
use backspin::settings::SignIn;
use backspin::storage::{Begin, Begun, HeldPart, ObjectAddress, PartAddress, ReadAddress, Stored};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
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
/// What the smallest file counts, in the service's own accounting.
const LEAST_COUNTED: u64 = 65_536;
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
    let address = |path: &str| format!("https://{HOST}/connect/{path}");
    SignIn {
        page: address("authorize"),
        tokens: address("token"),
        ends: address("revoke"),
        client: "backspin-desktop".to_owned(),
        scope: "offline_access".to_owned(),
        // To the account's page while no plan runs.
        leads_on: true,
        ..SignIn::default()
    }
}

/// Who is signed in, and the plan.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub email: String,
    pub plan: Option<Plan>,
    /// The account's page, for the browser.
    #[serde(rename = "accountPage")]
    pub page: String,
}

impl Account {
    /// The plan while it runs: clips may go up.
    pub fn running(&self) -> Option<&Plan> {
        self.plan.as_ref().filter(|plan| plan.status != Status::Ended)
    }

    /// Clips may be shared by a link: a running plan that includes it.
    pub fn can_share(&self) -> bool {
        self.running().is_some_and(|plan| plan.can_share)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Active,
    /// The last payment failed; the plan still runs.
    PaymentFailed,
    Ended,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub gigabytes: u64,
    pub status: Status,
    /// Whether it includes public links.
    #[serde(default)]
    pub can_share: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Room {
    /// The stored files and the uploads that have not finished.
    pub used_bytes: u64,
    /// None without a running plan.
    pub limit_bytes: Option<u64>,
    /// When the clips are deleted because the plan ended.
    pub deletion_at: Option<String>,
}

impl Room {
    /// [`Self::deletion_at`] as a time.
    pub fn deleted_at(&self) -> Option<Time> {
        self.deletion_at.as_deref().and_then(time_of)
    }
}

/// A timestamp of the service (RFC 3339).
fn time_of(text: &str) -> Option<Time> {
    let (date, clock) = text.split_once(['T', 't', ' '])?;
    let three_numbers = |text: &str, separator: char| {
        let numbers: Option<Vec<i64>> =
            text.split(separator).map(|number| number.parse().ok()).collect();
        <[i64; 3]>::try_from(numbers?).ok()
    };
    let [year, month, day] = three_numbers(date, '-')?;
    let [hour, minute, second] = three_numbers(clock.get(..8)?, ':')?;
    let is_of_fraction = |letter: char| letter == '.' || letter.is_ascii_digit();
    let minutes_ahead = minutes_ahead(clock.get(8..)?.trim_start_matches(is_of_fraction))?;
    // Howard Hinnant's `days_from_civil`: a year that begins in March has its leap day last.
    let year = if month <= 2 { year - 1 } else { year };
    let (era, year_of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(Time((((days * 24 + hour) * 60 + minute - minutes_ahead) * 60 + second) * 1000))
}

/// How far a zone (`Z`, `+01:30`) is ahead of UTC.
fn minutes_ahead(zone: &str) -> Option<i64> {
    if zone.eq_ignore_ascii_case("z") {
        return Some(0);
    }
    let (hours, minutes) = zone.get(1..)?.split_once(':')?;
    let minutes = hours.parse::<i64>().ok()? * 60 + minutes.parse::<i64>().ok()?;
    Some(if zone.starts_with('-') { -minutes } else { minutes })
}

pub async fn account() -> Result<Account, Unread> {
    look_up(t!("call.account"), "account").await
}

pub async fn room() -> Result<Room, Unread> {
    look_up(t!("call.storage"), "storage").await
}

/// Why something was not read, and how long the service asks to wait before the next try.
pub struct Unread {
    pub why: Error,
    pub wait: Option<Span>,
}

async fn look_up<T: DeserializeOwned>(what: &str, path: &str) -> Result<T, Unread> {
    let reply = send(what, http::get(api(path))).await;
    let reply = reply.map_err(|why| Unread { why, wait: None })?;
    read_reply(what, &reply).map_err(|why| {
        let seconds = reply.header("retry-after").and_then(|text| text.trim().parse::<u32>().ok());
        Unread { why, wait: seconds.map(|seconds| secs(i64::from(seconds))) }
    })
}

/// Starts an upload, or says that there is no room for it.
pub async fn begin(file: &Begin) -> Result<Result<Begun, Full>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Started {
        id: String,
        part_count: u32,
    }
    let part_size = file.part_bytes.max(LEAST_PART);
    let body = json!({ "name": file.name, "size": file.bytes, "partSize": part_size });
    let what = t!("call.start");
    let reply = send(what, http::post(api("storage/uploads")).json(&body)).await?;
    if let Some(full) = Full::of(reply.status(), &reply.text()) {
        return Ok(Err(full));
    }
    let started: Started = read_reply(what, &reply)?;
    Ok(Ok(Begun { upload: started.id, parts: started.part_count }))
}

/// The plan has no room for a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Full {
    used_bytes: u64,
    limit_bytes: u64,
}

impl Full {
    fn of(status: u16, body: &str) -> Option<Self> {
        let is_full = status >= 300 && problem(body).as_deref() == Some("not-enough-space");
        is_full.then(|| serde_json::from_str(body).ok()).flatten()
    }

    /// Whether only the uploads that ran out of time, `ended` bytes of them, are in the way of a
    /// file that takes `needs`.
    pub fn is_held(self, ended: u64, needs: u64) -> bool {
        self.used_bytes.saturating_sub(ended).saturating_add(needs) <= self.limit_bytes
    }
}

/// `size` as the service counts it against the plan.
pub fn counted(size: u64) -> u64 {
    size.max(LEAST_COUNTED)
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
    let Parts { parts } = ask(t!("call.resume"), http::get(of_upload(upload, "/parts")?)).await?;
    let held = |part: Part| HeldPart { number: part.number, bytes: part.size, etag: part.etag };
    Ok(parts.into_iter().map(held).collect())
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
    let body = json!({ "partNumbers": numbers });
    let request = http::post(of_upload(upload, "/part-urls")?).json(&body);
    let Parts { parts } = ask(t!("call.where"), request).await?;
    let address = |part: Part| PartAddress {
        number: part.number,
        bytes: part.length,
        url: part.url,
        holds: PART_HOLDS,
    };
    Ok(parts.into_iter().map(address).collect())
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
    fn from(object: Object) -> Self {
        let Object { id, name, size, etag } = object;
        Self { object: id, name, bytes: size, etag, at: 0 }
    }
}

pub async fn finish(upload: &str) -> Result<Stored> {
    let what = t!("call.finish");
    let reply = send(what, http::post(of_upload(upload, "/complete")?)).await?;
    let done = read_reply::<Object>(what, &reply).map(Stored::from);
    let lacks_part =
        matches!(problem(&reply.text()).as_deref(), Some("parts-missing" | "parts-mismatch"));
    if let Err(error) = &done
        && lacks_part
        && ended_uploads().await?.iter().any(|own| own.id == upload)
    {
        // Its time is over, so what it lacks never comes: it holds space for nothing.
        return Err(Error::of(FaultKind::Missing, error.to_string()));
    }
    done
}

pub async fn give_up(upload: &str) -> Result {
    ask(t!("call.clear"), http::delete(of_upload(upload, "")?)).await
}

/// An upload whose time ran out.
pub struct EndedUpload {
    pub id: String,
    /// What it still takes of the plan.
    pub counted_bytes: u64,
}

pub async fn ended_uploads() -> Result<Vec<EndedUpload>> {
    #[derive(Deserialize)]
    struct Upload {
        id: String,
        size: u64,
        ended: bool,
    }
    #[derive(Deserialize)]
    struct Uploads {
        uploads: Vec<Upload>,
    }
    let Uploads { uploads } = ask(t!("call.unfinished"), http::get(api("storage/uploads"))).await?;
    let ended = uploads.into_iter().filter(|upload| upload.ended);
    let ended =
        ended.map(|Upload { id, size, .. }| EndedUpload { id, counted_bytes: counted(size) });
    Ok(ended.collect())
}

/// What lies there as `object`. The service counts an address to read from as a clip watched.
pub async fn look(object: &str) -> Result<Stored> {
    let object: Object = ask(t!("call.ask"), http::get(of_object(object, "")?)).await?;
    Ok(object.into())
}

pub async fn read(object: &str) -> Result<ReadAddress> {
    #[derive(Deserialize)]
    struct Address {
        url: String,
        size: u64,
        etag: String,
    }
    let Address { url, size, etag } =
        ask(t!("call.ask"), http::get(of_object(object, "/read-url")?)).await?;
    Ok(ReadAddress { url, bytes: size, etag, holds: READ_HOLDS })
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
    let request = http::post(api("storage/read-urls")).json(&json!({ "ids": objects }));
    let Addresses { objects } = ask(t!("call.ask"), request).await?;
    let address = |Address { id, url, size }: Address| ObjectAddress {
        object: id,
        address: ReadAddress { url, bytes: size, holds: READ_HOLDS, ..ReadAddress::default() },
    };
    Ok(objects.into_iter().map(address).collect())
}

pub async fn list() -> Result<Vec<Stored>> {
    #[derive(Deserialize)]
    struct Page {
        objects: Vec<Object>,
        next: Option<String>,
    }
    let first_page = api("storage/objects");
    let mut stored = Vec::new();
    let mut address = first_page.clone();
    loop {
        let page: Page = ask(t!("call.list"), http::get(address)).await?;
        stored.extend(page.objects.into_iter().map(Stored::from));
        let Some(next) = page.next else { return Ok(stored) };
        address = format!("{first_page}?after={}", checked_id(&next)?);
    }
}

pub async fn delete(object: &str) -> Result {
    ask(t!("call.delete"), http::delete(of_object(object, "")?)).await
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
    let Shares { shares } = ask(t!("call.links"), http::get(api("shares"))).await?;
    Ok(shares)
}

/// Makes the link that `page` describes, or gives the one of the same file its words.
pub async fn share(page: Value) -> Result<Shared> {
    let what = t!("call.make_link");
    let shared: Shared = ask(what, http::post(api("shares")).json(&page)).await?;
    // The clipboard gets a page of the service and nothing else.
    if !is_own_page(&shared.url) {
        return Err(Error::new(t!("why.of_call", what, why = t!("why.foreign_link"))));
    }
    Ok(shared)
}

/// Ends the link; what it played stays.
pub async fn unshare(share: &str) -> Result {
    ask(t!("call.end_link"), http::delete(api(&format!("shares/{}", checked_id(share)?)))).await
}

/// Whether `address` is a page of the service itself.
pub fn is_own_page(address: &str) -> bool {
    address
        .strip_prefix("https://")
        .and_then(|without_scheme| without_scheme.strip_prefix(HOST)?.strip_prefix('/'))
        .is_some()
}

/// The address of a call.
fn api(path: &str) -> String {
    format!("https://{HOST}/api/v1/{path}")
}

fn of_upload(upload: &str, call: &str) -> Result<String> {
    Ok(api(&format!("storage/uploads/{}{call}", checked_id(upload)?)))
}

fn of_object(object: &str, call: &str) -> Result<String> {
    Ok(api(&format!("storage/objects/{}{call}", checked_id(object)?)))
}

/// `id` as part of an address, when it is one of the service and nothing that could name another path. It
/// comes from the file beside a clip, which anyone can write.
fn checked_id(id: &str) -> Result<&str> {
    let is_id = id.len() == 36 && id.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-');
    is_id.then_some(id).ok_or_else(|| Error::of(FaultKind::Missing, t!("why.no_clip")))
}

/// Sends `request` with the user's token; `what` it does goes into the error. An empty answer reads
/// as nothing.
async fn ask<T: DeserializeOwned>(what: &str, request: Request) -> Result<T> {
    let reply = send(what, request).await?;
    read_reply(what, &reply)
}

async fn send(what: &str, request: Request) -> Result<Reply> {
    let reply = request.secret_header("Authorization", "Bearer ", &token()).any_status().await;
    reply.map_err(|error| {
        let kind = error.kind().unwrap_or_default();
        Error::of(kind, t!("why.of_call", what, why = error.to_string()))
    })
}

fn read_reply<T: DeserializeOwned>(what: &str, reply: &Reply) -> Result<T> {
    if reply.status() >= 300 {
        return Err(refusal(what, reply.status(), &reply.text()));
    }
    let value = match reply.bytes() {
        [] => Ok(Value::Null),
        bytes => serde_json::from_slice(bytes),
    };
    let unread = || Error::of(FaultKind::Busy, t!("why.of_call", what, why = t!("why.unreadable")));
    value.and_then(serde_json::from_value).map_err(|_unread| unread())
}

/// The name of the refusal in an answer, after the last slash of its type.
fn problem(body: &str) -> Option<String> {
    let body: Value = serde_json::from_str(body).ok()?;
    let name = body["type"].as_str()?.strip_prefix(PROBLEM)?;
    name.rsplit('/').next().map(str::to_owned)
}

/// What a refusal means, and how it reads.
fn refusal(what: &str, status: u16, body: &str) -> Error {
    let name = problem(body).unwrap_or_default();
    let (kind, why) = match (name.as_str(), status) {
        ("no-plan", _) => (FaultKind::NotAllowed, t!("why.no_plan")),
        ("sharing-not-allowed", _) => (FaultKind::NotAllowed, t!("why.no_links")),
        ("not-enough-space", _) => (FaultKind::Full, t!("why.full")),
        ("too-many-uploads", _) => (FaultKind::Busy, t!("why.too_many_uploads")),
        ("upload-expired", _) => (FaultKind::Missing, t!("why.expired")),
        // The store answered every part, so it may pass; the program starts over when it does not.
        ("parts-missing" | "parts-mismatch", _) => (FaultKind::Busy, t!("why.lacks_part")),
        ("upload-discarded", _) => (FaultKind::Missing, t!("why.other_content")),
        ("store-refused", _) => (FaultKind::Failed, t!("why.store_refused_call")),
        ("too-many-requests", _) | (_, 429) => (FaultKind::Busy, t!("why.too_many_calls")),
        ("store-busy" | "store-unavailable" | "unavailable", _) | (_, 408 | 500..) => {
            (FaultKind::Busy, t!("why.service_busy"))
        }
        (_, 401) => return Error::of(FaultKind::NotAllowed, t!("why.signed_out")),
        (_, 404) => (FaultKind::Missing, t!("why.missing")),
        _ => (FaultKind::Failed, t!("why.service_refused")),
    };
    Error::of(kind, t!("why.answered", what, why, status))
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
            (409, typed("parts-missing"), FaultKind::Busy),
            (403, typed("no-plan"), FaultKind::NotAllowed),
            (502, typed("store-refused"), FaultKind::Failed),
            (502, "<html>".to_owned(), FaultKind::Busy),
            (404, String::new(), FaultKind::Missing),
            (400, "{}".to_owned(), FaultKind::Failed),
        ] {
            assert_eq!(refusal("", status, &body).kind(), Some(kind), "{status} {body}");
        }
    }

    #[test]
    fn the_contracts_storage_example_reads() {
        let room: Room = serde_json::from_str(
            r#"{"usedBytes":5,"storedBytes":5,"reservedBytes":0,"limitBytes":null,
            "deletionAt":"2027-01-18T12:00:00+00:00"}"#,
        )
        .unwrap();
        assert_eq!(room.deleted_at(), Some(Time(1_800_273_600_000)));
    }

    #[test]
    fn a_refusal_says_what_was_asked_and_why_not() {
        let said = refusal(t!("call.account"), 502, "<html>").to_string();
        assert_eq!(said, "Reading the account: the service cannot do it now (HTTP 502)");
    }

    /// Space that uploads which never finished hold is none the user has to buy.
    #[test]
    fn a_full_plan_tells_what_is_only_held() {
        let body = format!(
            r#"{{"type":"{PROBLEM}storage/not-enough-space","usedBytes":90,"limitBytes":100}}"#
        );
        let full = Full::of(409, &body).unwrap();
        assert!(full.is_held(30, 40) && !full.is_held(29, 40));
        assert_eq!(Full::of(503, "<html>"), None);
    }

    #[test]
    fn a_timestamp_of_the_service_is_a_time() {
        let at = Some(Time(1_800_273_600_000));
        assert_eq!(time_of("2027-01-18T12:00:00+00:00"), at);
        assert_eq!(time_of("2027-01-18T13:30:00.1234567+01:30"), at);
        assert_eq!(time_of("2024-02-29T00:00:00Z"), Some(Time(1_709_164_800_000)));
        assert_eq!((time_of("soon"), time_of("2027-01-18")), (None, None));
    }

    /// An older service does not name the ability; an ended plan has none.
    #[test]
    fn only_a_running_plan_that_says_so_shares() {
        let can_share = |plan: &str| {
            let text = format!(r#"{{"email":"ada@example.com","plan":{plan},"accountPage":""}}"#);
            serde_json::from_str::<Account>(&text).unwrap().can_share()
        };
        assert!(!can_share("null"));
        assert!(!can_share(r#"{"gigabytes":250,"status":"Active"}"#));
        assert!(!can_share(r#"{"gigabytes":250,"status":"Ended","canShare":true}"#));
        assert!(can_share(r#"{"gigabytes":250,"status":"Active","canShare":true}"#));
    }

    #[test]
    fn an_id_from_a_file_never_names_another_path() {
        assert!(checked_id("0197f0aa-0000-7000-8000-000000000001").is_ok());
        assert!(checked_id("../account").is_err() && checked_id("").is_err());
    }
}
