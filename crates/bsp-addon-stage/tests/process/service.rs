//! A stand-in for the service and its store on a loopback port, written from the contract: the
//! sign-in's three addresses, the account, the space, the uploads with their parts, the objects
//! and their signed addresses, the links. A test sets what it answers ([`StandIn::set`]) and reads what it
//! was asked ([`StandIn::calls`]).
//!
//! It is strict where the real one is: a part with another length than signed, without its
//! `Content-MD5`, or with an `x-amz-` header is refused, and a call without an access token that
//! holds gets 401. One holds until it runs out ([`StandIn::end_access`]), also when a newer one was
//! given meanwhile: two calls refused at the same time may bring one each. The refresh token spent
//! last is taken once more, for an answer that was lost; any other spent one ends the sign-in.
//!
//! Every run of the add-on gets a port of its own ([`StandIn::next_door`]), and the stand-in hears
//! nothing more on the one before. A run ends inside the test's process, so a thread of it can
//! outlive it, which the program's end rules out for the real one; such a thread spent the refresh
//! token of the next run and ended its sign-in.

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use bsp_cloud::verify::{Md5, expected_etag};
use serde_json::{Value, json};

use super::rig::{OWN, waits_for};

/// The bytes of a part a stalling store takes first.
const STALLS_AT: u64 = 1000;
const PROBLEM: &str = "tag:northbyte.sh,2026:storage/";

/// An upload that has not finished.
#[derive(Clone)]
pub struct Upload {
    pub name: String,
    pub size: u64,
    pub part_size: u64,
    pub parts: BTreeMap<u32, Vec<u8>>,
    pub is_ended: bool,
}

/// A stored object.
#[derive(Clone)]
pub struct Object {
    pub name: String,
    pub bytes: Vec<u8>,
    pub etag: String,
}

/// An answer in place of the real one: the method of the call, a part of its path, the status and the
/// body.
pub type Refusal = (&'static str, &'static str, u16, Value);

/// Answers the stand-in keeps after it did what was asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Holds {
    #[default]
    Nothing,
    /// To every upload that begins.
    Begun,
    /// To every part the store has whole.
    Parts,
    /// To every upload that is completed: its object is there.
    Completions,
    /// To every upload that is given up: it is gone.
    GivenUp,
    /// To every link that is made: it works.
    Links,
}

/// What the stand-in holds and answers.
#[derive(Default)]
pub struct State {
    pub port: u16,
    pub plan: Option<&'static str>,
    pub email: &'static str,
    pub limit: u64,
    /// The plan's `canShare`; `None` is a service from before the links, without their calls.
    pub can_share: Option<bool>,
    /// The links by their ids, each as the app described it.
    pub shares: BTreeMap<String, Value>,
    pub blocked: bool,
    pub deletion_at: Option<String>,
    pub uploads: BTreeMap<String, Upload>,
    pub objects: BTreeMap<String, Object>,
    ids: u32,
    /// The refresh token that holds.
    refresh: Option<String>,
    /// The refresh token spent last, until it is taken once more.
    spent: Option<String>,
    /// The access tokens that still hold.
    access: Vec<String>,
    /// How many of each were given out.
    given: u32,
    pub revoked: u32,
    /// The code and the challenge of the browser's part.
    code: Option<(String, String)>,
    /// Signed addresses given out before this count ran out: the store answers `ran_out`, or 403.
    pub signed: u32,
    pub signed_from: u32,
    pub ran_out: Option<u16>,
    /// Answers to give once in place of the real one. Only for a call that one part of the app alone
    /// makes: the account is read for the page, for the list of the clips and after an upload, and the
    /// one a test means may come second.
    pub once: Vec<Refusal>,
    /// The answer to every such call until this is none again.
    pub refuses: Option<Refusal>,
    /// The seconds those answers name until the next try.
    pub retry_after: u32,
    /// The host its signed addresses name in place of its own.
    pub foreign: Option<&'static str>,
    /// The answers to a refresh it loses from now on: the tokens are spent, the connection closes.
    pub loses_refreshes: u32,
    /// It keeps the answer to a sign-out until this is false again.
    pub holds_sign_outs: bool,
    /// The store stalls in the middle of every part from this number on.
    pub stalls_from: Option<u32>,
    /// Parts it stalled in so far, and those it stalls in now.
    pub stalled: u32,
    pub stalling: u32,
    /// The answers it keeps until this changes again, and how many it kept so far.
    pub holds: Holds,
    /// The app is not there yet: nothing is answered, so nothing that comes of an answer is missed.
    pub is_early: bool,
    pub held: u32,
    /// Every call as `METHOD path`, without the query.
    pub calls: Vec<String>,
    /// Connections accepted.
    pub opened: u32,
    /// Calls on their way: one that is answered, or whose connection closed, is none. The host
    /// keeps a connection open for its next call.
    pub open: u32,
    pub problems: Vec<String>,
}

impl State {
    fn id(&mut self) -> String {
        self.ids += 1;
        format!("00000000-0000-7000-8000-{:012x}", self.ids)
    }

    /// The address of the link `id`; none may reach a log.
    pub fn link(id: &str) -> String {
        format!("https://cloud.backspin-clips.com/s/veiled-{id}")
    }

    /// Whether it was asked `call`.
    pub fn called(&self, call: &str) -> bool {
        self.calls.iter().any(|asked| asked == call)
    }

    pub fn used(&self) -> u64 {
        let least = |size: u64| size.max(65_536);
        let objects = self.objects.values().map(|object| least(object.bytes.len() as u64));
        objects.chain(self.uploads.values().map(|upload| least(upload.size))).sum()
    }

    /// New tokens, in place of the last ones.
    fn tokens(&mut self) -> Value {
        self.given += 1;
        let (refresh, access) =
            (format!("hush-refresh-{}", self.given), format!("hush-access-{}", self.given));
        self.refresh = Some(refresh.clone());
        self.access.push(access.clone());
        json!({ "access_token": access, "token_type": "Bearer", "expires_in": 3600,
                "refresh_token": refresh })
    }

    fn sign(&mut self, path: &str) -> String {
        self.signed += 1;
        let host = self.foreign.unwrap_or("127.0.0.1");
        format!("http://{host}:{}/store/{path}?signature=hush-{}", self.port, self.signed)
    }
}

type Shared = Arc<(Mutex<State>, Condvar)>;

/// The stand-in (module doc).
#[derive(Clone)]
pub struct StandIn(Shared);

struct Call {
    method: String,
    path: String,
    query: BTreeMap<String, String>,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
    _on_its_way: OnItsWay,
}

struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

fn reply(status: u16, body: &Value) -> Reply {
    let body = if body.is_null() { Vec::new() } else { body.to_string().into_bytes() };
    Reply { status, headers: Vec::new(), body }
}

/// A refusal of the storage calls, by its name in the contract.
pub fn problem(name: &str) -> Value {
    json!({ "type": format!("{PROBLEM}{name}") })
}

fn form(text: &str) -> BTreeMap<String, String> {
    oauth2::url::form_urlencoded::parse(text.as_bytes()).into_owned().collect()
}

/// One call of [`State::open`], until this goes.
struct OnItsWay(StandIn);

impl OnItsWay {
    fn new(service: &StandIn) -> Self {
        service.set(|state| state.open += 1);
        Self(service.clone())
    }
}

impl Drop for OnItsWay {
    fn drop(&mut self) {
        self.0.set(|state| state.open -= 1);
    }
}

impl StandIn {
    /// A service with a running plan of `limit` bytes.
    pub fn start(limit: u64) -> Self {
        let plan = Some("Active");
        let state = State { limit, plan, email: "ada@example.com", ..State::default() };
        let service = Self(Arc::new((Mutex::new(state), Condvar::new())));
        service.next_door();
        service
    }

    /// Listens on a new port from now on, and on no other (module doc).
    pub fn next_door(&self) -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect(OWN);
        let port = listener.local_addr().expect(OWN).port();
        self.set(|state| state.port = port);
        let serving = self.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let service = serving.clone();
                let is_heard = service.set(|state| {
                    let is_heard = state.port == port;
                    state.opened += u32::from(is_heard);
                    is_heard
                });
                if !is_heard {
                    return;
                }
                std::thread::spawn(move || {
                    service.serve(&stream, port);
                    let _gone = stream.shutdown(Shutdown::Both);
                });
            }
        });
        port
    }

    pub fn now(&self) -> MutexGuard<'_, State> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes what it holds and answers.
    pub fn set<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let changed = change(&mut self.now());
        self.0.1.notify_all();
        changed
    }

    /// The calls so far that hold `part`.
    pub fn calls(&self, part: &str) -> usize {
        self.now().calls.iter().filter(|call| call.contains(part)).count()
    }

    /// Blocks until `wanted` holds.
    pub fn until(&self, what: &str, wanted: impl Fn(&State) -> bool) {
        waits_for(what);
        let held = self.0.1.wait_while(self.now(), |state| !wanted(state));
        drop(held.unwrap_or_else(PoisonError::into_inner));
    }

    /// A refresh token of a sign-in that holds.
    pub fn refresh_token(&self) -> String {
        self.set(|state| {
            let _answer = state.tokens();
            state.refresh.clone().expect(OWN)
        })
    }

    /// The service ends every sign-in.
    pub fn end_sign_ins(&self) {
        self.set(|state| (state.refresh, state.access) = (None, Vec::new()));
    }

    /// The access tokens run out.
    pub fn end_access(&self) {
        self.set(|state| state.access.clear());
    }

    /// The browser's part up to the redirect: checks what the app asked for in `address` and
    /// gives the address the browser is sent back to.
    pub fn connect(&self, address: &str) -> String {
        let url = oauth2::url::Url::parse(address).expect(OWN);
        let asked = form(url.query().unwrap_or_default());
        assert_eq!(url.path(), "/connect/authorize");
        assert_eq!(asked["client_id"], "backspin-desktop");
        assert_eq!((&*asked["response_type"], &*asked["scope"]), ("code", "offline_access"));
        assert_eq!(asked["code_challenge_method"], "S256");
        let back = &asked["redirect_uri"];
        assert!(back.starts_with("http://127.0.0.1:") && back.ends_with("/callback"), "{back}");
        let challenge = asked["code_challenge"].clone();
        self.set(|state| state.code = Some(("hush-code".to_owned(), challenge)));
        format!("{back}?code=hush-code&state={}", asked["state"])
    }

    fn serve(&self, stream: &TcpStream, port: u16) {
        let mut reader = BufReader::new(stream);
        while let Some(call) = self.read(&mut reader, port) {
            if call.path == "/connect/revoke" {
                self.until("the sign-out is let go on", |state| !state.holds_sign_outs);
            }
            if self.now().is_early {
                self.until("the app is there", |state| !state.is_early);
            }
            let reply = self.set(|state| (state.port == port).then(|| answer(state, &call)));
            let Some(reply) = reply else { return };
            if call.method == "POST" && call.path.ends_with("/storage/uploads") {
                self.keep_back(Holds::Begun);
            }
            if call.method == "POST" && call.path.ends_with("/shares") {
                self.keep_back(Holds::Links);
            }
            if call.path.ends_with("/complete") {
                self.keep_back(Holds::Completions);
            }
            if call.method == "DELETE" && call.path.contains("/storage/uploads/") {
                self.keep_back(Holds::GivenUp);
            }
            let is_lost = call.path == "/connect/token"
                && self.set(|state| {
                    let left = state.loses_refreshes.checked_sub(1);
                    state.loses_refreshes = left.unwrap_or(0);
                    left.is_some()
                });
            if is_lost {
                return;
            }
            let mut head = format!("HTTP/1.1 {} X\r\n", reply.status);
            for (name, value) in &reply.headers {
                head.extend([*name, ": ", value, "\r\n"]);
            }
            if reply.status != 204 {
                head.extend(["content-length: ", &reply.body.len().to_string(), "\r\n"]);
            }
            head.push_str("\r\n");
            let mut to = stream;
            if to.write_all(head.as_bytes()).and_then(|()| to.write_all(&reply.body)).is_err() {
                return;
            }
        }
    }

    /// Keeps an answer of the kind `held` back while the test says so.
    fn keep_back(&self, held: Holds) {
        if self.now().holds == held {
            self.set(|state| state.held += 1);
            self.until("the answers are let go", |state| state.holds != held);
        }
    }

    fn read(&self, reader: &mut BufReader<&TcpStream>, port: u16) -> Option<Call> {
        let mut line = String::new();
        reader.read_line(&mut line).ok().filter(|read| *read > 0)?;
        let mut words = line.split_whitespace();
        let (method, target) = (words.next()?.to_owned(), words.next()?.to_owned());
        let (path, query) = target.split_once('?').unwrap_or((&target, ""));
        let (path, query) = (path.to_owned(), form(query));
        let on_its_way = OnItsWay::new(self);
        let mut headers = BTreeMap::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).ok().filter(|read| *read > 0)?;
            let Some((name, value)) = line.trim_end().split_once(':') else { break };
            headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
        }
        let length: u64 = headers.get("content-length").and_then(|n| n.parse().ok()).unwrap_or(0);
        self.set(|state| {
            (state.port == port).then(|| state.calls.push(format!("{method} {path}")))
        })?;
        let number: Option<u32> = path.rsplit('/').next().and_then(|number| number.parse().ok());
        let from = self.now().stalls_from.filter(|_| method == "PUT");
        let is_stalled = from.is_some_and(|from| number.is_some_and(|number| number >= from));
        let takes = if is_stalled { STALLS_AT.min(length) } else { length };
        let mut body = Vec::new();
        reader.by_ref().take(takes).read_to_end(&mut body).ok()?;
        if is_stalled {
            // It answers nothing until the app goes away.
            self.set(|state| {
                state.stalled += 1;
                state.stalling += 1;
            });
            let _rest = reader.read_to_end(&mut Vec::new());
            self.set(|state| state.stalling -= 1);
            return None;
        }
        if method == "PUT" {
            self.keep_back(Holds::Parts);
        }
        (body.len() as u64 == length).then_some(Call {
            method,
            path,
            query,
            headers,
            body,
            _on_its_way: on_its_way,
        })
    }
}

fn answer(state: &mut State, call: &Call) -> Reply {
    let is_it = |(method, path, ..): &Refusal| *method == call.method && call.path.contains(path);
    let once = state.once.iter().position(is_it).map(|at| state.once.remove(at));
    let refused = once.or_else(|| state.refuses.clone().filter(is_it));
    if let Some((_, _, status, body)) = refused {
        let mut reply = reply(status, &body);
        reply.headers.push(("retry-after", state.retry_after.to_string()));
        return reply;
    }
    if let Some(path) = call.path.strip_prefix("/store/") {
        return store(state, call, path);
    }
    if call.path.starts_with("/connect/") {
        return connect(state, call);
    }
    let agent = call.headers.get("user-agent").map_or_default(String::as_str);
    if agent != concat!("Backspin/", env!("CARGO_PKG_VERSION")) {
        state.problems.push(format!("the app calls itself {agent:?}"));
    }
    let token = call.headers.get("authorization").and_then(|own| own.strip_prefix("Bearer "));
    if !token.is_some_and(|token| state.access.iter().any(|held| held == token)) {
        return reply(401, &json!({ "title": "Unauthorized" }));
    }
    api(state, call)
}

fn connect(state: &mut State, call: &Call) -> Reply {
    let sent = form(&String::from_utf8_lossy(&call.body));
    let of = |name: &str| sent.get(name).cloned().unwrap_or_default();
    let refused = reply(400, &json!({ "error": "invalid_grant" }));
    if call.path == "/connect/revoke" {
        if state.refresh.as_ref() == Some(&of("token")) {
            state.revoked += 1;
            state.refresh = None;
        }
        return reply(200, &json!({}));
    }
    match &*of("grant_type") {
        "authorization_code" => {
            let Some((code, challenge)) = state.code.take() else { return refused };
            let verifier = oauth2::PkceCodeVerifier::new(of("code_verifier"));
            let made = oauth2::PkceCodeChallenge::from_code_verifier_sha256(&verifier);
            if of("code") != code || made.as_str() != challenge {
                return refused;
            }
            reply(200, &state.tokens())
        }
        "refresh_token" if state.refresh.as_ref() == Some(&of("refresh_token")) => {
            state.spent = state.refresh.take();
            reply(200, &state.tokens())
        }
        "refresh_token" if state.spent.as_ref() == Some(&of("refresh_token")) => {
            state.spent = None;
            reply(200, &state.tokens())
        }
        _ => {
            // A spent token ends the whole sign-in.
            (state.refresh, state.access) = (None, Vec::new());
            refused
        }
    }
}

fn api(state: &mut State, call: &Call) -> Reply {
    let path = call.path.trim_start_matches("/api/v1/");
    let steps: Vec<&str> = path.split('/').collect();
    let body: Value = serde_json::from_slice(&call.body).unwrap_or_default();
    let is_running = matches!(state.plan, Some("Active" | "PaymentFailed"));
    match (&*call.method, &*steps) {
        ("GET", ["account"]) => {
            let plan = state.plan.map(|status| {
                let mut plan = json!({ "id": "Space250Gb", "gigabytes": 250, "status": status,
                        "paidThrough": "2027-01-18T10:00:00+00:00", "cancelAtPeriodEnd": false });
                if let Some(can_share) = state.can_share {
                    plan["canShare"] = json!(can_share);
                }
                plan
            });
            reply(
                200,
                &json!({ "email": state.email, "plan": plan,
                "accountPage": "https://cloud.backspin-clips.com/account" }),
            )
        }
        ("GET", ["storage"]) => {
            let limit = is_running.then_some(state.limit);
            reply(
                200,
                &json!({ "usedBytes": state.used(), "storedBytes": 0, "reservedBytes": 0,
                                "limitBytes": limit, "deletionAt": state.deletion_at }),
            )
        }
        ("POST", ["storage", "uploads"]) => start(state, &body, is_running),
        ("GET", ["storage", "uploads"]) => {
            let uploads: Vec<Value> = state
                .uploads
                .iter()
                .map(|(id, upload)| {
                    json!({ "id": id, "name": upload.name, "size": upload.size,
                            "partSize": upload.part_size, "partCount": 1,
                            "expiresAt": "2027-01-18T10:00:00+00:00", "ended": upload.is_ended })
                })
                .collect();
            reply(200, &json!({ "uploads": uploads }))
        }
        ("GET", ["storage", "objects"]) => {
            // Two pages, so the walk over them is walked.
            let after = call.query.get("after").cloned().unwrap_or_default();
            let mut left = state.objects.iter().filter(|(id, _)| **id > after);
            let page: Vec<Value> = left.by_ref().take(2).map(|(id, o)| stored(id, o)).collect();
            let next = left.next().and_then(|_| page.last()).map(|last| last["id"].clone());
            reply(200, &json!({ "objects": page, "next": next }))
        }
        ("GET", ["storage", "objects", id]) => {
            state.objects.get(*id).map_or_else(missing, |own| reply(200, &stored(id, own)))
        }
        ("GET", ["storage", "objects", id, "read-url"]) => {
            let Some(object) = state.objects.get(*id).cloned() else { return missing() };
            let url = state.sign(&format!("object/{id}"));
            reply(
                200,
                &json!({ "url": url, "expiresAt": "2027-01-18T10:00:00+00:00",
                                "size": object.bytes.len(), "etag": object.etag }),
            )
        }
        ("POST", ["storage", "read-urls"]) => read_urls(state, &body),
        ("DELETE", ["storage", "objects", id]) => {
            state.objects.remove(*id).map_or_else(missing, |_| reply(204, &Value::Null))
        }
        ("DELETE", ["storage", "uploads", id]) => {
            state.uploads.remove(*id).map_or_else(missing, |_| reply(204, &Value::Null))
        }
        (_, ["storage", "uploads", id, what]) => upload(state, id, what, &body),
        (method, ["shares", rest @ ..]) if state.can_share.is_some() => {
            shares(state, (method, rest), body)
        }
        _ => missing(),
    }
}

/// The addresses of many small objects; one that is not there or is large is left out.
fn read_urls(state: &mut State, body: &Value) -> Reply {
    let ids = body["ids"].as_array().cloned().unwrap_or_default();
    if ids.is_empty() || ids.len() > 500 {
        return reply(400, &json!({ "errors": {} }));
    }
    let mut objects = Vec::new();
    for id in ids.iter().filter_map(Value::as_str) {
        let object = state.objects.get(id).cloned();
        if let Some(object) = object.filter(|object| object.bytes.len() <= 1 << 20) {
            let url = state.sign(&format!("object/{id}"));
            let size = object.bytes.len();
            objects.push(json!({ "id": id, "url": url, "size": size, "etag": object.etag }));
        }
    }
    reply(200, &json!({ "expiresAt": "2027-01-18T10:00:00+00:00", "objects": objects }))
}

fn shares(state: &mut State, call: (&str, &[&str]), body: Value) -> Reply {
    match call {
        ("GET", []) => {
            let row = |(id, share): (&String, &Value)| {
                json!({ "id": id, "objectId": share["objectId"], "url": State::link(id),
                        "title": share["title"], "quality": share["quality"],
                        "createdAt": "2027-01-18T10:00:00+00:00", "views": 3,
                        "blocked": state.blocked })
            };
            let rows: Vec<Value> = state.shares.iter().map(row).collect();
            reply(200, &json!({ "shares": rows }))
        }
        ("POST", []) => {
            if state.can_share != Some(true) {
                return reply(403, &problem("sharing-not-allowed"));
            }
            let object = |name: &str| body[name].as_str().map(str::to_owned);
            let is_stored =
                |id: Option<String>| id.is_none_or(|id| state.objects.contains_key(&id));
            if object("objectId").is_none()
                || !["objectId", "posterId", "previewId"].into_iter().map(object).all(is_stored)
            {
                return missing();
            }
            let held = state.shares.iter().find(|(_, share)| share["objectId"] == body["objectId"]);
            let held = held.map(|(id, _)| id.clone());
            let status = if held.is_some() { 200 } else { 201 };
            let id = held.unwrap_or_else(|| state.id());
            state.shares.insert(id.clone(), body);
            let created = "2027-01-18T10:00:00+00:00";
            reply(status, &json!({ "id": id, "url": State::link(&id), "createdAt": created }))
        }
        ("DELETE", [id]) => {
            state.shares.remove(*id).map_or_else(missing, |_| reply(204, &Value::Null))
        }
        _ => missing(),
    }
}

fn missing() -> Reply {
    reply(404, &json!({ "title": "Not Found" }))
}

fn stored(id: &str, object: &Object) -> Value {
    json!({ "id": id, "name": object.name, "size": object.bytes.len(), "partSize": 5_242_880,
            "etag": object.etag, "createdAt": "2027-01-18T10:00:00+00:00" })
}

fn start(state: &mut State, body: &Value, is_running: bool) -> Reply {
    if !is_running {
        return reply(403, &problem("no-plan"));
    }
    let of = |name: &str| body[name].as_u64().unwrap_or(0);
    let (size, part_size) = (of("size"), of("partSize"));
    if size == 0 || part_size < 5_242_880 {
        return reply(400, &json!({ "errors": {} }));
    }
    let used = state.used();
    if used + size.max(65_536) > state.limit {
        let mut body = problem("not-enough-space");
        (body["usedBytes"], body["limitBytes"]) = (json!(used), json!(state.limit));
        return reply(409, &body);
    }
    let name = body["name"].as_str().unwrap_or_default().to_owned();
    let id = state.id();
    let parts = BTreeMap::new();
    let upload = Upload { name: name.clone(), size, part_size, parts, is_ended: false };
    state.uploads.insert(id.clone(), upload);
    reply(
        201,
        &json!({ "id": id, "name": name, "size": size, "partSize": part_size,
        "partCount": size.div_ceil(part_size), "expiresAt": "2027-01-18T10:00:00+00:00" }),
    )
}

fn part_length(upload: &Upload, number: u32) -> u64 {
    let before = u64::from(number - 1) * upload.part_size;
    upload.size.saturating_sub(before).min(upload.part_size)
}

fn upload(state: &mut State, id: &str, what: &str, body: &Value) -> Reply {
    if what == "complete"
        && let Some(object) = state.objects.get(id)
    {
        return reply(200, &stored(id, object));
    }
    let Some(upload) = state.uploads.get(id).cloned() else { return missing() };
    if upload.is_ended {
        return reply(410, &problem("upload-expired"));
    }
    match what {
        "part-urls" => {
            let numbers = body["partNumbers"].as_array().cloned().unwrap_or_default();
            let parts: Vec<Value> = numbers
                .iter()
                .filter_map(|number| u32::try_from(number.as_u64()?).ok())
                .map(|number| {
                    let url = state.sign(&format!("part/{id}/{number}"));
                    json!({ "partNumber": number, "length": part_length(&upload, number),
                            "url": url })
                })
                .collect();
            reply(200, &json!({ "expiresAt": "2027-01-18T10:00:00+00:00", "parts": parts }))
        }
        "parts" => {
            let part = |(number, bytes): (&u32, &Vec<u8>)| {
                json!({ "partNumber": number, "size": bytes.len(),
                        "etag": Md5::of(bytes).to_string() })
            };
            let parts: Vec<Value> = upload.parts.iter().map(part).collect();
            reply(200, &json!({ "parts": parts }))
        }
        "complete" => {
            let bytes: Vec<u8> = upload.parts.values().flatten().copied().collect();
            if bytes.len() as u64 != upload.size {
                return reply(409, &problem("parts-missing"));
            }
            let md5s: Vec<Md5> = upload.parts.values().map(|part| Md5::of(part)).collect();
            let etag = format!("\"{}\"", expected_etag(&md5s, false));
            let object = Object { name: upload.name, bytes, etag };
            let answer = reply(200, &stored(id, &object));
            state.uploads.remove(id);
            state.objects.insert(id.to_owned(), object);
            answer
        }
        _ => missing(),
    }
}

fn store(state: &mut State, call: &Call, path: &str) -> Reply {
    let signed: u32 = call
        .query
        .get("signature")
        .and_then(|signature| signature.strip_prefix("hush-")?.parse().ok())
        .unwrap_or(0);
    if signed == 0 || signed <= state.signed_from {
        return reply(state.ran_out.unwrap_or(403), &Value::Null);
    }
    if call.headers.keys().any(|name| name.starts_with("x-amz-") || name == "authorization") {
        state.problems.push("a header the store must not get".to_owned());
    }
    let steps: Vec<&str> = path.split('/').collect();
    match (&*call.method, &*steps) {
        ("PUT", ["part", id, number]) => {
            let number: u32 = number.parse().unwrap_or(1);
            let Some(upload) = state.uploads.get_mut(*id) else { return missing() };
            let md5 = Md5::of(&call.body);
            if call.body.len() as u64 != part_length(upload, number) {
                return reply(403, &Value::Null);
            }
            if call.headers.get("content-md5") != Some(&md5.to_base64()) {
                return reply(400, &Value::Null);
            }
            upload.parts.insert(number, call.body.clone());
            let mut reply = reply(200, &Value::Null);
            reply.headers.push(("etag", format!("\"{md5}\"")));
            reply
        }
        ("GET", ["object", id]) => {
            let Some(object) = state.objects.get(*id) else { return missing() };
            if call.headers.get("if-match").is_some_and(|etag| *etag != object.etag) {
                return reply(412, &Value::Null);
            }
            let range = call.headers.get("range").and_then(|r| r.strip_prefix("bytes="));
            let (from, to) = range.and_then(|range| range.split_once('-')).unwrap_or(("0", ""));
            let from: usize = from.parse().unwrap_or(0);
            let to = to.parse::<usize>().map_or(object.bytes.len(), |to| to + 1);
            let (to, total) = (to.min(object.bytes.len()), object.bytes.len());
            let Some(bytes) = object.bytes.get(from..to).filter(|bytes| !bytes.is_empty()) else {
                return reply(416, &Value::Null);
            };
            let held = format!("bytes {from}-{}/{total}", to - 1);
            let headers = vec![("etag", object.etag.clone()), ("content-range", held)];
            Reply { status: 206, headers, body: bytes.to_vec() }
        }
        _ => missing(),
    }
}
