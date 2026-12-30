//! A place whose addresses the add-on signs, as a target of the transfers
//! ([`SignedTarget`]): the add-on makes the calls that control an upload and says where each part
//! goes ([`Signs`], the contract's `backspin.signs/1`), and the bytes go straight between this PC
//! and the store.
//!
//! # An upload
//! Every object is an upload in parts, also a picture of one part. The service names it: the
//! upload's id is the object's once it is finished, and that id is what a sidecar records.
//!
//! **A reservation runs out.** An upload the service gave up by then, and one whose parts it cannot
//! list, is asked for its completion once, because the last run may have asked and never heard;
//! else it is given up and the clip starts over ([`Problem::Missing`]).
//!
//! **Ended uploads** hold space until they are given up. [`sweep`] does it at the start and `begin`
//! when an object does not fit, before it asks once more: one upload after the other, and one at a
//! time over all jobs. An upload whose journal holds every part is completed instead. One that has
//! not ended is never touched: it may be another PC's, or its own journal resumes it.
//!
//! # The speed test
//! It is an upload like any other that is given up instead of finished, so no object comes of it and
//! its space is free again (`speed_test`).
//!
//! # The addresses
//! An address is a secret for as long as it holds: it is in no log line and no error, and the types
//! here have no `Debug`. It is taken only when it leads to a host the add-on may reach
//! ([`Signs::may_reach`]). How long it holds is counted on this PC's own clock from the moment it
//! came. The parts' are asked for [`BATCH`] at a time, for the one upload that is on its way; the
//! read addresses of at most [`KEPT`] objects are kept, over all streams.
//!
//! # Stopping
//! [`Target::hang_up`] ends the calls in flight, those to the store and those to the add-on.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::storage::{
    Begin, Begun, HeldPart, ObjectAddress, PartAddress, ReadAddress, Stored, WhichParts,
};
use backspin_contract::{Blob, decode, encode};
use bsp_cloud::http::{
    Calls, Line, Lines, read_into, read_range, read_text, retry_after, transport_error,
};
use bsp_cloud::journal::{self, Journal};
use bsp_cloud::measure;
use bsp_cloud::target::{
    ByteRange, HeldPiece, ObjectPlan, Piece, PieceDone, Probe, Problem, Proof, RemoteRef,
    RemoteStat, Resume, Session, Target, TargetError, TargetTraits,
};
use bsp_cloud::verify::bare_etag;
use bsp_i18n::{Kept, Text, kept, text};
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::ByteSize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use ureq::SendBody;
use ureq::http::{Request, Response, Uri};

use super::missing::Known;
use super::speed_test;

/// Part addresses asked for at once (our own).
const BATCH: u32 = 64;
/// Objects whose read address is kept (our own).
const KEPT: usize = 64;
/// An address is not used in its last moments (our own).
const MARGIN: TimeSpan = TimeSpan::from_secs(60);

/// The add-on that signs the addresses, as the host reaches it.
pub trait Signs: Send + Sync {
    /// Calls `method` of the add-on's `backspin.signs/1`. What it returned, or why it did not,
    /// goes to `answer`, also when the add-on stops in the middle.
    fn call(&self, method: &str, args: Blob, answer: SyncSender<Result<Blob, Fault>>);

    /// Whether the add-on may reach this host.
    fn may_reach(&self, host: &str) -> bool;

    /// The address of the service, for the route the quiet line watches.
    fn home(&self) -> String;
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the targets of one storage share (module doc).
#[derive(Clone)]
pub(super) struct Shared(Arc<Common>);

struct Common {
    signs: Arc<dyn Signs>,
    clock: Arc<dyn Clock>,
    /// The journals of the uploads on their way.
    journals: PathBuf,
    /// Names the speed test's upload while there is one (`speed_test`).
    speed_test: PathBuf,
    reads: Mutex<HashMap<String, Arc<Slot>>>,
    /// Held while ended uploads are given up.
    clearing: Mutex<()>,
    has_no_room: AtomicBool,
    /// An upload that ends here is one this PC has known, and each that begins is noted.
    known: Arc<Known>,
    /// Hears that an object was not there to be read.
    gone: Box<dyn Fn() + Send + Sync>,
}

/// One object's address and until when it is used. Its lock is held while a new one is asked for,
/// so the reads of a stream that run side by side ask once.
#[derive(Default)]
struct Slot(Mutex<Option<(ReadAddress, Timestamp)>>);

impl Shared {
    pub(super) fn new(
        signs: Arc<dyn Signs>,
        clock: Arc<dyn Clock>,
        (journals, speed_test): (PathBuf, PathBuf),
        (known, gone): (Arc<Known>, Box<dyn Fn() + Send + Sync>),
    ) -> Self {
        Self(Arc::new(Common {
            signs,
            clock,
            journals,
            speed_test,
            reads: Mutex::default(),
            clearing: Mutex::default(),
            has_no_room: AtomicBool::new(false),
            known,
            gone,
        }))
    }

    pub(super) fn home(&self) -> String {
        self.0.signs.home()
    }

    /// Whether an object did not fit since this was asked last.
    pub(super) fn had_no_room(&self) -> bool {
        self.0.has_no_room.swap(false, Ordering::AcqRel)
    }

    fn slot(&self, object: &str) -> Arc<Slot> {
        let mut slots = lock(&self.0.reads);
        if slots.len() >= KEPT && !slots.contains_key(object) {
            // A stream whose address goes asks for a new one.
            slots.clear();
        }
        Arc::clone(slots.entry(object.to_owned()).or_default())
    }

    fn until(&self, holds: backspin_contract::clip::Span) -> Timestamp {
        let holds = TimeSpan::from_millis(holds.millis());
        self.0.clock.now() + if holds > MARGIN { holds - MARGIN } else { TimeSpan::ZERO }
    }
}

/// The upload whose parts go.
struct Open {
    upload: String,
    count: u32,
    until: Timestamp,
    addresses: BTreeMap<u32, PartAddress>,
}

/// The place for one job or one stream (module doc): hanging it up ends its calls alone.
pub(super) struct SignedTarget {
    shared: Shared,
    /// What the user calls the place.
    name: String,
    /// The calls to the store.
    store: Calls,
    /// The calls to the add-on that wait.
    calls: Mutex<HashMap<u64, SyncSender<Result<Blob, Fault>>>>,
    number: AtomicU64,
    open: Mutex<Option<Open>>,
    /// The object the last `finish` made, for the look at it that follows.
    finished: Mutex<Option<Stored>>,
    /// The last upload whose completion was asked for here: giving it up takes its object too,
    /// should the store have made it.
    asked: Mutex<Option<String>>,
}

impl SignedTarget {
    /// The place over `lines` to its store.
    pub(super) fn new(shared: Shared, name: String, lines: &Lines) -> Self {
        Self {
            shared,
            name,
            store: lines.calls(),
            calls: Mutex::default(),
            number: AtomicU64::new(0),
            open: Mutex::default(),
            finished: Mutex::default(),
            asked: Mutex::default(),
        }
    }

    /// Calls the add-on and waits for its answer or for a hang-up.
    fn call<A: Serialize, R: DeserializeOwned>(
        &self,
        what: Text,
        method: &str,
        args: A,
    ) -> Result<R, TargetError> {
        let bytes = self.asked(method, args).map_err(|fault| failed(what, &fault))?;
        decode(&bytes.0).map_err(|_malformed| {
            TargetError::of_call(Problem::Rejected, what, text!("storage.signed.no_answer"))
        })
    }

    /// The same in the add-on's own terms.
    fn asked<A: Serialize>(&self, method: &str, args: A) -> Result<Blob, Fault> {
        // The add-on's answer and a hang-up's: neither waits for the other.
        let (answer, heard) = sync_channel(2);
        let number = self.number.fetch_add(1, Ordering::Relaxed);
        lock(&self.calls).insert(number, answer.clone());
        self.shared.0.signs.call(method, Blob(encode(&args)), answer);
        let heard = heard.recv();
        lock(&self.calls).remove(&number);
        let gone = || Fault { kind: FaultKind::Unreachable, text: String::new() };
        heard.unwrap_or_else(|_nobody| Err(gone()))
    }

    /// Ends the public links of `clip`, whose copy is `object`; why one may still work, in the
    /// add-on's words.
    pub(super) fn unshare(&self, clip: ClipId, object: &str) -> Result<(), Kept> {
        let clip = backspin_contract::clip::ClipId(clip.as_u128());
        let ended = self.asked("unshare", (clip, object));
        ended.map(|_nothing| ()).map_err(|fault| why_of(&fault))
    }

    /// `url` when it leads to a host the add-on may reach.
    fn checked(&self, url: &str) -> Result<(), TargetError> {
        let is_allowed = url.parse::<Uri>().is_ok_and(|uri| {
            let has_user = uri.authority().is_some_and(|own| own.as_str().contains('@'));
            let host = uri.host().unwrap_or_default().to_ascii_lowercase();
            let is_here = matches!(host.as_str(), "127.0.0.1" | "localhost");
            let is_safe = uri.scheme_str() == Some("https") || is_here;
            !has_user && is_safe && self.shared.0.signs.may_reach(&host)
        });
        if is_allowed {
            return Ok(());
        }
        Err(self.foreign())
    }

    /// The service named an address the add-on may not reach.
    fn foreign(&self) -> TargetError {
        TargetError::new(Problem::BadSetup, kept!("storage.signed.foreign", name = &self.name))
    }

    fn start(&self, object: &ObjectPlan) -> Result<Begun, TargetError> {
        let file = Begin {
            name: object.name.clone(),
            bytes: object.size.as_bytes(),
            part_bytes: object.part_size.as_bytes(),
            is_test: object.name == measure::OBJECT,
        };
        self.call(text!("storage.call.begin"), "begin", (file,))
    }

    fn complete(&self, upload: &str) -> Result<Stored, TargetError> {
        let stored: Stored = self.call(text!("storage.call.finish"), "finish", (upload,))?;
        self.shared.0.known.uploaded(&stored.object);
        *lock(&self.finished) = Some(stored.clone());
        Ok(stored)
    }

    /// Every file of the account.
    pub(super) fn objects(&self) -> Result<Vec<Stored>, TargetError> {
        self.call(text!("storage.call.list"), "list", ())
    }

    /// Where the small ones among `objects` are read from, by their names.
    pub(super) fn addresses(
        &self,
        objects: Vec<String>,
    ) -> Result<HashMap<String, ReadAddress>, TargetError> {
        let what = text!("storage.call.ask");
        let given: Vec<ObjectAddress> = self.call(what, "reads", (objects,))?;
        for own in &given {
            self.checked(&own.address.url)?;
        }
        Ok(given.into_iter().map(|own| (own.object, own.address)).collect())
    }

    /// The `size` bytes of the small file at `address`.
    pub(super) fn fetch(&self, address: &ReadAddress, size: u64) -> Result<Vec<u8>, TargetError> {
        const WHAT: Text = text!("storage.call.read");
        let answer = self.store(WHAT, Request::get(&address.url), SendBody::none());
        let (answer, _line) = answer.map_err(|(_status, error)| error)?;
        let mut bytes = vec![0; usize::try_from(size).unwrap_or(0)];
        let read = read_into(WHAT, answer.into_body(), &mut bytes)?;
        bytes.truncate(read);
        Ok(bytes)
    }

    /// An object that did not fit (module doc, Ended uploads).
    fn start_after_clearing(&self, object: &ObjectPlan) -> Result<Begun, TargetError> {
        {
            let _one_at_a_time = lock(&self.shared.0.clearing);
            give_up_ended(self, &self.shared.0.journals)?;
        }
        let begun = self.start(object);
        if begun.as_ref().is_err_and(|error| error.is(Problem::Full)) {
            self.shared.0.has_no_room.store(true, Ordering::Release);
        }
        begun
    }

    /// The upload `resume` names, which the service gave up (module doc, A reservation).
    fn given_up(&self, upload: &str, error: TargetError) -> TargetError {
        if self.complete(upload).is_ok() {
            return TargetError::new(Problem::Missing, text!("storage.signed.finished_before"));
        }
        if !error.is(Problem::Missing)
            && let Err(error) = self.give_up(upload)
        {
            tracing::debug!("An upload that was given up stays for the next time: {error}");
        }
        TargetError::new(Problem::Missing, error.what)
    }

    fn give_up(&self, upload: &str) -> Result<(), TargetError> {
        self.call(text!("storage.call.give_up"), "give_up", (upload,))
    }

    fn remove(&self, object: &str) -> Result<(), TargetError> {
        lock(&self.shared.0.reads).remove(object);
        self.call(text!("storage.call.delete"), "delete", (object,))
    }

    /// The address of part `number` of `upload`: one at hand, or the first of a new batch. The
    /// parts that go side by side wait for one batch together.
    fn part(&self, upload: &str, number: u32) -> Result<PartAddress, TargetError> {
        let gone = || TargetError::new(Problem::Missing, text!("storage.signed.not_open"));
        let mut held = lock(&self.open);
        let open = held.as_mut().filter(|open| open.upload == upload).ok_or_else(gone)?;
        if self.shared.0.clock.now() >= open.until {
            open.addresses.clear();
        }
        if let Some(address) = open.addresses.get(&number) {
            return Ok(address.clone());
        }
        let last = number.saturating_add(BATCH - 1).min(open.count.max(number));
        let which = WhichParts { upload: upload.to_owned(), numbers: (number..=last).collect() };
        let parts: Vec<PartAddress> = self.call(text!("storage.call.where"), "parts", (which,))?;
        for part in &parts {
            self.checked(&part.url)?;
        }
        let holds = parts.iter().map(|part| part.holds).min().unwrap_or_default();
        open.until = self.shared.until(holds);
        open.addresses = parts.into_iter().map(|part| (part.number, part)).collect();
        let none = || TargetError::new(Problem::Busy, text!("storage.signed.no_address"));
        open.addresses.get(&number).cloned().ok_or_else(none)
    }

    /// The address `object` is read from: the one at hand while it holds, unless a new one is
    /// wanted.
    fn read_address(&self, object: &str, is_new: bool) -> Result<ReadAddress, TargetError> {
        let slot = self.shared.slot(object);
        let mut held = lock(&slot.0);
        if let Some((address, until)) = &*held
            && !is_new
            && self.shared.0.clock.now() < *until
        {
            return Ok(address.clone());
        }
        let address: ReadAddress = self.call(text!("storage.call.ask"), "read", (object,))?;
        self.checked(&address.url)?;
        *held = Some((address.clone(), self.shared.until(address.holds)));
        Ok(address)
    }

    /// Sends `request` to the store with `body`; an answer of 300 or above is the failure it
    /// names, with its status. The answer comes with its line, which goes back once it is read.
    fn store(
        &self,
        what: Text,
        request: ureq::http::request::Builder,
        body: SendBody<'_>,
    ) -> Result<(Response<ureq::Body>, Line), (u16, TargetError)> {
        let request = request.body(body).map_err(|_error| (0, self.foreign()))?;
        let server = request.uri().authority().map_or("", |own| own.as_str()).to_owned();
        let line = self.store.line(&server);
        let answer = line.agent().run(request);
        let mut answer = answer.map_err(|error| (0, transport_error(what, &error)))?;
        let status = answer.status();
        if status.is_success() {
            return Ok((answer, line));
        }
        // Its text may name what was signed, so it is only read to keep the connection.
        let _unread = read_text(answer.body_mut());
        let (problem, words): (_, Kept) = match status.as_u16() {
            400 => (Problem::Damaged, text!("storage.store.not_taken").into()),
            // The address ran out, 401 or 403 by the store; the caller asks for a new one.
            401 | 403 => (Problem::Busy, text!("storage.store.address_over").into()),
            404 => (Problem::Missing, kept!("storage.store.missing", name = &self.name)),
            412 => (Problem::Replaced, text!("storage.store.replaced").into()),
            416 => (Problem::PastEnd, text!("storage.store.ends_before").into()),
            408 | 429 | 500.. => (Problem::Busy, text!("storage.store.busy").into()),
            _ => (Problem::Rejected, text!("storage.store.refused").into()),
        };
        let words = kept!("storage.store.answered", why = words, status = status.as_u16());
        let mut error = TargetError::of_call(problem, what, words);
        let wait = answer.headers().get("retry-after").and_then(|value| value.to_str().ok());
        error.retry_after = retry_after(wait);
        Err((status.as_u16(), error))
    }

    fn read_range(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        const WHAT: Text = text!("storage.call.read");
        let room = usize::try_from(range.len).unwrap_or(usize::MAX).min(into.len());
        let Some(into) = into.get_mut(..room).filter(|into| !into.is_empty()) else {
            return Ok(0);
        };
        let last = range.start.saturating_add(u64::try_from(room).unwrap_or(u64::MAX)) - 1;
        let get = |url: &str| {
            let mut request =
                Request::get(url).header("range", format!("bytes={}-{last}", range.start));
            if let Some(etag) = &remote.etag {
                request = request.header("if-match", format!("\"{}\"", bare_etag(etag)));
            }
            self.store(WHAT, request, SendBody::none())
        };
        let answer = match get(&self.read_address(&remote.object, false)?.url) {
            // The address ran out before its time: a new one, once.
            Err((401 | 403, _refused)) => get(&self.read_address(&remote.object, true)?.url),
            answer => answer,
        };
        let (answer, _line) = answer.map_err(|(_status, error)| error)?;
        let (head, body) = answer.into_parts();
        read_range(WHAT, (head.status, &head.headers), body, (range.start, into))
    }
}

/// What an answer of the add-on means to a transfer. Its words are the add-on's own.
fn failed(what: Text, fault: &Fault) -> TargetError {
    let problem = match fault.kind {
        FaultKind::Unreachable | FaultKind::Lost => Problem::Unreachable,
        FaultKind::Busy => Problem::Busy,
        FaultKind::Missing => Problem::Missing,
        FaultKind::Full => return TargetError::new(Problem::Full, fault.text.clone()),
        // The user has to do something: sign in, pay, allow it. A key that is gone says nothing
        // about the object, which stays what it was.
        FaultKind::NotAllowed | FaultKind::NotSetUp => Problem::KeysRefused,
        FaultKind::Declined => Problem::Stopped,
        FaultKind::Failed => Problem::Rejected,
    };
    TargetError::of_call(problem, what, why_of(fault))
}

/// The add-on's words, or that it had none.
fn why_of(fault: &Fault) -> Kept {
    if fault.text.is_empty() {
        return text!("storage.signed.no_answer").into();
    }
    fault.text.clone().into()
}

impl Target for SignedTarget {
    fn traits(&self) -> TargetTraits {
        TargetTraits {
            reads_ranges: true,
            proves_copy: true,
            keeps_bytes: true,
            resumes: true,
            needs_sign_in: true,
            daily_count: false,
        }
    }

    fn check(&self) -> Result<Probe, TargetError> {
        let _ended: Vec<String> = self.call(text!("storage.call.unfinished"), "ended", ())?;
        Ok(Probe { can_delete: true, stores_crc64nvme: false, proof: Proof::Ahead })
    }

    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        let (upload, count, held) = if let Some(Resume { upload_id }) = resume {
            let what = text!("storage.call.resume");
            let list: Vec<HeldPart> = match self.call(what, "held", (upload_id,)) {
                Ok(list) => list,
                Err(error) if matches!(error.problem, Problem::Missing | Problem::Rejected) => {
                    return Err(self.given_up(upload_id, error));
                }
                Err(error) => return Err(error),
            };
            let held = list.into_iter().map(|part| HeldPiece {
                number: part.number,
                len: part.bytes,
                etag: part.etag,
            });
            let parts = object.size.as_bytes().div_ceil(object.part_size.as_bytes().max(1));
            (upload_id.clone(), u32::try_from(parts).unwrap_or(u32::MAX), held.collect())
        } else {
            // A speed test makes no room: the clips may fit all the same.
            let is_test = object.name == measure::OBJECT;
            let begun = match self.start(object) {
                Err(error) if error.is(Problem::Full) && !is_test => {
                    self.start_after_clearing(object)?
                }
                begun => begun?,
            };
            if is_test {
                speed_test::began(&self.shared.0.speed_test, &begun.upload);
            }
            (begun.upload, begun.parts, Vec::new())
        };
        self.shared.0.known.began(&upload);
        let (until, addresses) = (self.shared.0.clock.now(), BTreeMap::new());
        *lock(&self.open) = Some(Open { upload: upload.clone(), count, until, addresses });
        Ok(Session {
            object: upload.clone(),
            upload_id: Some(upload),
            held,
            checksum: false,
            clip: None,
        })
    }

    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        const WHAT: Text = text!("storage.call.part");
        let address = self.part(&session.object, piece.number)?;
        if address.bytes != piece.len {
            let why = text!("storage.signed.other_length");
            return Err(TargetError::of_call(Problem::Rejected, WHAT, why));
        }
        let mut request =
            Request::builder().method("PUT").uri(&address.url).header("content-length", piece.len);
        if let Some(md5) = piece.md5 {
            request = request.header("content-md5", md5.to_base64());
        }
        let sent = self.store(WHAT, request, SendBody::from_reader(piece.body));
        let (mut answer, _line) = sent.map_err(|(status, error)| {
            if matches!(status, 401 | 403)
                && let Some(open) = &mut *lock(&self.open)
            {
                open.addresses.clear();
            }
            error
        })?;
        let _nothing = read_text(answer.body_mut());
        let etag = answer.headers().get("etag").and_then(|value| value.to_str().ok());
        Ok(PieceDone {
            number: piece.number,
            len: piece.len,
            md5: piece.md5,
            etag: etag.unwrap_or_default().to_owned(),
            crc64nvme: None,
        })
    }

    fn finish(
        &self,
        session: &Session,
        _pieces: &[PieceDone],
        _crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError> {
        *lock(&self.asked) = Some(session.object.clone());
        let stored = self.complete(&session.object)?;
        Ok(RemoteRef { object: stored.object, etag: Some(bare_etag(&stored.etag)) })
    }

    fn abort(&self, session: &Session) -> Result<(), TargetError> {
        let given_up = self.give_up(&session.object);
        if given_up.as_ref().err().is_none_or(|error| error.is(Problem::Missing)) {
            speed_test::ended(&self.shared.0.speed_test, &session.object);
        }
        match given_up {
            Err(error)
                if error.is(Problem::Missing)
                    && lock(&self.asked).take_if(|own| *own == session.object).is_some() =>
            {
                self.remove(&session.object)
            }
            given_up => given_up,
        }
    }

    /// The uploads whose time ran out (module doc, Ended uploads). Those of one object it cannot
    /// tell, but for this PC's speed test: a name is a label here, and another PC may be sending one
    /// of the same name.
    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Session>, TargetError> {
        let session = |id: String| Session {
            object: id.clone(),
            upload_id: Some(id),
            held: Vec::new(),
            checksum: false,
            clip: None,
        };
        if object == Some(measure::OBJECT) {
            return Ok(speed_test::left(&self.shared.0.speed_test)
                .map(session)
                .into_iter()
                .collect());
        }
        if object.is_some() {
            let what = text!("storage.signed.not_by_name");
            return Err(TargetError::new(Problem::Unsupported, what));
        }
        let ended: Vec<String> = self.call(text!("storage.call.unfinished"), "ended", ())?;
        Ok(ended.into_iter().map(session).collect())
    }

    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        let just_made = lock(&self.finished).take_if(|stored| stored.object == remote.object);
        let (size, etag) = if let Some(stored) = just_made {
            (stored.bytes, stored.etag)
        } else {
            let address = self.read_address(&remote.object, true)?;
            (address.bytes, address.etag)
        };
        let (size, etag) = (ByteSize::from_bytes(size), bare_etag(&etag));
        Ok(RemoteStat { size, etag, crc64nvme: None })
    }

    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        let read = self.read_range(remote, range, into);
        if read.as_ref().is_err_and(|error| error.is(Problem::Missing)) {
            (self.shared.0.gone)();
        }
        read
    }

    fn delete(&self, remote: &RemoteRef) -> Result<(), TargetError> {
        self.remove(&remote.object)
    }

    fn hang_up(&self) {
        self.store.hang_up();
        for (_, answer) in lock(&self.calls).drain() {
            let stopped = Fault { kind: FaultKind::Declined, text: String::new() };
            // The add-on's answer may be there already: then it counts.
            let _answered = answer.try_send(Err(stopped));
        }
    }
}

/// What is cleared at the start (`crate::copies::Sweep`): the journals too old to resume, what a
/// stopped speed test left, then the ended uploads; how many uploads went.
pub(super) fn sweep(
    target: &dyn Target,
    journals: &Path,
    now: WallTime,
) -> Result<u32, TargetError> {
    let expired = journal::remove_expired(journals, now);
    if expired > 0 {
        tracing::info!("Removed {expired} upload journals too old to resume.");
    }
    Ok(measure::clear_leftovers(target)? + give_up_ended(target, journals)?)
}

/// Gives up the ended uploads of `target` (module doc, Ended uploads); how many went.
fn give_up_ended(target: &dyn Target, journals: &Path) -> Result<u32, TargetError> {
    let mut gone = 0;
    for upload in target.unfinished(None)? {
        // Its completion may have been asked for and never answered: only a clear no gives it up.
        if is_whole(journals, &upload.object)
            && !matches!(target.finish(&upload, &[], None), Err(error) if error.is(Problem::Missing))
        {
            continue;
        }
        match target.abort(&upload) {
            Ok(()) => gone += 1,
            Err(error) if error.is(Problem::Missing) => gone += 1,
            // This one stays until the next start; the others may still go.
            Err(error) if error.is(Problem::Rejected) => {}
            Err(error) => {
                tracing::info!("The ended uploads stay for the next time: {error}");
                break;
            }
        }
    }
    Ok(gone)
}

/// Whether a journal in `journals` names `upload` and holds every part of its file.
fn is_whole(journals: &Path, upload: &str) -> bool {
    let Ok(files) = std::fs::read_dir(journals) else { return false };
    files.flatten().filter_map(|file| Journal::load(&file.path())).any(|journal| {
        journal.upload_id.as_deref() == Some(upload) && journal.bytes_done() == journal.file_size
    })
}

#[cfg(test)]
#[path = "signed_tests.rs"]
mod tests;
