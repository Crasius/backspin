//! A target in memory, for the tests of the transfers here and of the uploader and the app
//! (feature `test-support`).
//!
//! It behaves as an S3 target does where the transfers can tell: an object from one piece has
//! its MD5 as `ETag`, a multipart object the MD5 of the parts' MD5s with their count; a piece
//! whose bytes do not have the MD5 it came with is refused as damaged; a read with an `ETag`
//! fails on a replaced object. A test bends it with [`FakeTarget::fail_next`] (the next calls
//! of one kind fail with a given error), [`FakeTarget::forget_uploads`] (the target lost its
//! unfinished uploads), [`FakeTarget::opaque_etags`] (an `ETag` that is no MD5, as with
//! server-side encryption) and [`FakeTarget::set_traits`], and reads what happened from
//! [`FakeTarget::sent_parts`] and [`FakeTarget::object`]. Its names are given once and are keys, and it
//! keeps no versions, unless [`FakeTarget::names_as_a_folder`], [`FakeTarget::go_by_id`] or
//! [`FakeTarget::keep_versions`] say so. The marks of its names count from 1 ([`marked`]). Another PC does
//! something in the very moment before a call with [`FakeTarget::meanwhile`], and an answer is lost
//! with [`FakeTarget::lose_answer`].

use std::collections::{BTreeMap, VecDeque};
use std::io::Read;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use super::{
    ByteRange, HeldPiece, ObjectPlan, Over, Piece, PieceDone, Probe, Problem, Proof, Recorded,
    RemoteRef, RemoteStat, Resume, Session, Target, TargetError, TargetTraits, Unfinished, names,
};
use crate::target::word::Word;
use crate::verify::{Crc64Nvme, Md5, bare_etag, expected_etag};

/// The calls a test can make fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Begin,
    Send,
    Finish,
    Abort,
    Stat,
    Read,
    Delete,
}

/// The root the fake puts every object under, as an S3 target puts its prefix.
pub const ROOT: &str = "fake-root";

/// The name the fake gives as its `nth` one, of an object that is to be called `name`.
pub fn marked(name: &str, nth: u64) -> String {
    names::with_mark(&format!("{ROOT}/{name}"), &format!("{nth:016x}"))
}

/// Something another PC does before a call of the kind.
type Between = (Call, Box<dyn FnOnce(&FakeTarget) + Send>);

/// Whether a part has to come with its MD5.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ahead {
    Taken,
    Wanted,
}

struct State {
    /// What its clock says.
    now: WallTime,
    /// The objects under each name, the newest last; more than one where versions are kept.
    objects: BTreeMap<String, Vec<Stored>>,
    /// The versions so far, where they are kept.
    versions: Option<u32>,
    names: Names,
    /// The names given so far.
    given: u64,
    between: Vec<Between>,
    uploads: BTreeMap<String, Upload>,
    failures: VecDeque<(Call, TargetError)>,
    lost: Option<Call>,
    sent_parts: Vec<u32>,
    next_upload: u32,
    opaque_etags: bool,
    no_checksums: bool,
    proof: Proof,
    md5: Ahead,
    /// The next part arrives damaged; whether the target says what it got.
    damaged: Option<bool>,
    deleted: u32,
    /// How many objects each call of [`Target::delete_many`] was for, where it takes many.
    many: Option<Vec<usize>>,
    hang_ups: u32,
}

/// How it names its objects.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Names {
    /// By a name that is given once, as a bucket's.
    Once,
    /// By an id nobody else ever has.
    Ids,
    /// As the clips are called; a name may be taken.
    Folder,
}

struct Stored {
    bytes: Vec<u8>,
    etag: String,
    version: Option<String>,
    /// When it came, by the target's clock.
    written: WallTime,
}

impl State {
    /// The object that has the name `object` now.
    fn current(&self, object: &str) -> Option<&Stored> {
        self.objects.get(object)?.last()
    }

    /// Stores an object under `object`; the version it is.
    fn store(&mut self, object: &str, bytes: Vec<u8>, etag: String) -> Option<String> {
        let version = self.versions.as_mut().map(|versions| {
            *versions += 1;
            format!("v{versions}")
        });
        let under = self.objects.entry(object.to_owned()).or_default();
        if version.is_none() {
            under.clear();
        }
        let written = self.now;
        under.push(Stored { bytes, etag, version: version.clone(), written });
        version
    }

    /// Fails when the answer of this `call` is lost.
    fn answers(&mut self, call: Call) -> Result<(), TargetError> {
        match self.lost.take_if(|lost| *lost == call) {
            Some(_) => Err(TargetError::new(Problem::Unreachable, "the answer was lost")),
            None => Ok(()),
        }
    }

    /// Whether an object of `session` may take its name now.
    fn is_clear(&self, session: &Session) -> Result<(), TargetError> {
        match (self.current(&session.object), &session.over) {
            // As a bucket does with a write that has no condition.
            (_, None) if self.names != Names::Folder => Ok(()),
            (None, None | Some(Over::Nothing)) => Ok(()),
            (Some(now), Some(Over::One(over))) if over.matches(&self.stat(now)) => Ok(()),
            (None, Some(Over::One(_))) => Err(missing("object")),
            _ => Err(TargetError::taken("the fake")),
        }
    }

    fn stat(&self, stored: &Stored) -> RemoteStat {
        RemoteStat {
            size: ByteSize::from_bytes(u64::try_from(stored.bytes.len()).unwrap_or(u64::MAX)),
            etag: stored.etag.clone(),
            crc64nvme: (!self.no_checksums).then(|| Crc64Nvme::of(&stored.bytes)),
            version: stored.version.clone(),
        }
    }
}

struct Upload {
    object: String,
    /// When it began, as [`FakeTarget::at`] says.
    since: WallTime,
    parts: BTreeMap<u32, (Vec<u8>, String)>,
}

/// A target in memory (module doc).
pub struct FakeTarget {
    state: Mutex<State>,
    /// Notified under the state's lock when a part arrived whole.
    arrived: Condvar,
    traits: Mutex<TargetTraits>,
}

impl Default for FakeTarget {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeTarget {
    /// A target with the traits of an S3 target.
    pub fn new() -> Self {
        let traits = TargetTraits {
            reads_ranges: true,
            proves_copy: true,
            keeps_bytes: true,
            resumes: true,
            needs_sign_in: false,
            daily_count: false,
        };
        let state = State {
            now: WallTime::from_unix_millis(0),
            objects: BTreeMap::new(),
            versions: None,
            names: Names::Once,
            given: 0,
            between: Vec::new(),
            uploads: BTreeMap::new(),
            failures: VecDeque::new(),
            lost: None,
            sent_parts: Vec::new(),
            next_upload: 0,
            opaque_etags: false,
            no_checksums: false,
            proof: Proof::Ahead,
            md5: Ahead::Taken,
            damaged: None,
            deleted: 0,
            many: None,
            hang_ups: 0,
        };
        Self { state: Mutex::new(state), arrived: Condvar::new(), traits: Mutex::new(traits) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_traits(&self, traits: TargetTraits) {
        *self.traits.lock().unwrap_or_else(PoisonError::into_inner) = traits;
    }

    /// Makes the next `times` calls of `call` fail with `error`.
    pub fn fail_next(&self, call: Call, times: usize, error: &TargetError) {
        let mut state = self.state();
        state.failures.extend(std::iter::repeat_n((call, error.clone()), times));
    }

    /// It keeps every version of an object from now on.
    pub fn keep_versions(&self) {
        self.state().versions.get_or_insert(0);
    }

    /// It deletes many objects with one call from now on.
    pub fn takes_many(&self) {
        self.state().many.get_or_insert_default();
    }

    /// How many objects each such call was for.
    pub fn many(&self) -> Vec<usize> {
        self.state().many.clone().unwrap_or_default()
    }

    /// It takes a name for an id that only one object ever has, as a service that names each itself.
    pub fn go_by_id(&self) {
        self.state().names = Names::Ids;
    }

    /// It names a new object as its clip is called, else the first of ` (2)`, ` (3)`, .., refuses one under a
    /// name that is taken, and gives every upload an id, as a folder on a share does.
    pub fn names_as_a_folder(&self) {
        self.state().names = Names::Folder;
    }

    /// It names new objects once again, as at first: what it was given as a folder is what an earlier build
    /// left in a bucket.
    pub fn names_as_a_bucket(&self) {
        self.state().names = Names::Once;
    }

    /// The next call of `call` is done, and its answer does not arrive.
    pub fn lose_answer(&self, call: Call) {
        self.state().lost = Some(call);
    }

    /// `does` happens once, right before the next call of `call` is answered: what another PC does in
    /// that moment.
    pub fn meanwhile(&self, call: Call, does: impl FnOnce(&Self) + Send + 'static) {
        self.state().between.push((call, Box::new(does)));
    }

    /// The target loses every unfinished upload.
    pub fn forget_uploads(&self) {
        self.state().uploads.clear();
    }

    /// Objects get an `ETag` that is no MD5 from now on.
    pub fn opaque_etags(&self) {
        self.state().opaque_etags = true;
    }

    /// The target takes and stores no checksum from now on, as an S3 service without
    /// CRC64NVME: its sessions go without one and it reports none.
    pub fn no_checksums(&self) {
        self.state().no_checksums = true;
    }

    /// Parts are proven by `proof` from now on, as a connection test found.
    pub fn proves_by(&self, proof: Proof) {
        self.state().proof = proof;
    }

    /// A part without its MD5 is refused from now on, as in a bucket that locks its objects.
    pub fn wants_md5(&self) {
        self.state().md5 = Ahead::Wanted;
    }

    /// The next piece arrives with one bit turned. A target with checksums of its own says what it
    /// got when `is_told`.
    pub fn damage_next(&self, is_told: bool) {
        self.state().damaged = Some(is_told);
    }

    /// Its clock says `now`: uploads begin then from now on.
    pub fn at(&self, now: WallTime) {
        self.state().now = now;
    }

    /// Replaces the bytes of the part `number` the target holds of every unfinished upload.
    pub fn replace_held_part(&self, number: u32, bytes: &[u8]) {
        for upload in self.state().uploads.values_mut() {
            upload.parts.insert(number, (bytes.to_vec(), format!("\"{}\"", Md5::of(bytes))));
        }
    }

    /// Stores `bytes` as `object` (its full name), in place of what was there; what a copy records of
    /// it.
    pub fn put_object(&self, object: &str, bytes: &[u8]) -> Recorded {
        self.put_in_parts(object, bytes, None)
    }

    /// The same as an upload in parts of `len` bytes stores it.
    pub fn put_in_parts(&self, object: &str, bytes: &[u8], len: Option<usize>) -> Recorded {
        let mut state = self.state();
        let md5s: Vec<Md5> = bytes.chunks(len.unwrap_or(bytes.len()).max(1)).map(Md5::of).collect();
        let etag = etag_for(&state, &md5s, len.is_none());
        state.store(object, bytes.to_vec(), etag);
        let stat = state.current(object).map(|stored| state.stat(stored));
        Recorded { object: object.to_owned(), stat: stat.unwrap_or_default() }
    }

    /// The bytes of `object` (its full name).
    pub fn object(&self, object: &str) -> Option<Vec<u8>> {
        self.state().current(object).map(|stored| stored.bytes.clone())
    }

    /// How many versions of `object` there are.
    pub fn versions_of(&self, object: &str) -> usize {
        self.state().objects.get(object).map_or(0, Vec::len)
    }

    /// The full names of the stored objects.
    pub fn objects(&self) -> Vec<String> {
        self.state().objects.keys().cloned().collect()
    }

    /// The numbers of the parts that arrived whole, in order, multipart and single alike.
    pub fn sent_parts(&self) -> Vec<u32> {
        self.state().sent_parts.clone()
    }

    /// Blocks until `count` parts arrived whole.
    pub fn await_sent_parts(&self, count: usize) {
        let held = self.arrived.wait_while(self.state(), |state| state.sent_parts.len() < count);
        drop(held.unwrap_or_else(PoisonError::into_inner));
    }

    /// How many objects were deleted, and how often [`Target::hang_up`] was called.
    pub fn deleted(&self) -> u32 {
        self.state().deleted
    }

    pub fn hang_ups(&self) -> u32 {
        self.state().hang_ups
    }

    fn failing(&self, call: Call) -> Result<(), TargetError> {
        // Found and taken under one lock: the parts of an upload come side by side.
        let between = {
            let mut state = self.state();
            let at = state.between.iter().position(|(kind, _)| *kind == call);
            at.map(|at| state.between.remove(at))
        };
        if let Some((_, does)) = between {
            does(self);
        }
        let mut state = self.state();
        match state.failures.iter().position(|(failing, _)| *failing == call) {
            Some(at) => {
                Err(state.failures.remove(at).map_or_else(|| missing("failure"), |(_, e)| e))
            }
            None => Ok(()),
        }
    }
}

fn missing(what: &str) -> TargetError {
    TargetError::new(Problem::Missing, format!("the {what} is not there"))
}

fn replaced() -> TargetError {
    TargetError::new(Problem::Replaced, "another object took its place")
}

fn etag_for(state: &State, md5s: &[Md5], single: bool) -> String {
    if state.opaque_etags {
        return format!("\"opaque-{}\"", md5s.len());
    }
    format!("\"{}\"", expected_etag(md5s, single))
}

impl Target for FakeTarget {
    fn traits(&self) -> TargetTraits {
        *self.traits.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn check(&self) -> Result<Probe, TargetError> {
        Ok(Probe { can_delete: true, stores_crc64nvme: true, proof: self.proof() })
    }

    fn proof(&self) -> Proof {
        self.state().proof
    }

    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        self.failing(Call::Begin)?;
        let name = if object.is_full_name {
            object.name.clone()
        } else {
            format!("{ROOT}/{}", object.name)
        };
        let mut state = self.state();
        let is_known = state.names == Names::Ids && state.objects.contains_key(&name);
        let name = if is_known { format!("{name}#{}", state.sent_parts.len()) } else { name };
        let is_sent = object.is_single() || state.proof == Proof::Ahead;
        let checksum = object.checksum && is_sent && !state.no_checksums;
        let over = object.over.clone();
        let session =
            |upload_id, held| Session { object: name.clone(), upload_id, held, checksum, over };
        if let Some(resume) = resume {
            let upload = state.uploads.get(&resume.upload_id).ok_or_else(|| missing("upload"))?;
            let held = upload
                .parts
                .iter()
                .map(|(&number, (bytes, etag))| HeldPiece {
                    number,
                    len: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
                    etag: etag.clone(),
                })
                .collect();
            return Ok(session(Some(resume.upload_id.clone()), held));
        }
        if object.is_single() && state.names != Names::Folder {
            return Ok(session(None, Vec::new()));
        }
        state.next_upload += 1;
        let since = state.now;
        let upload_id = format!("upload-{}", state.next_upload);
        state.uploads.insert(
            upload_id.clone(),
            Upload { object: name.clone(), since, parts: BTreeMap::new() },
        );
        Ok(session(Some(upload_id), Vec::new()))
    }

    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        self.failing(Call::Send)?;
        let mut bytes = Vec::new();
        piece.body.read_to_end(&mut bytes).map_err(|error| {
            TargetError::new(Problem::Unreachable, format!("the body failed: {error}"))
        })?;
        if piece.md5.is_none() && self.state().md5 == Ahead::Wanted {
            return Err(TargetError::new(Problem::Rejected, "the piece has no MD5"));
        }
        let damaged = self.state().damaged.take();
        if let Some(byte) = bytes.first_mut().filter(|_| damaged.is_some()) {
            *byte ^= 1;
        }
        let whole = u64::try_from(bytes.len()).is_ok_and(|len| len == piece.len);
        let checksum_holds = piece.crc64nvme.is_none_or(|crc| crc == Crc64Nvme::of(&bytes));
        let md5 = Md5::of(&bytes);
        if !whole || piece.md5.is_some_and(|sent| sent != md5) || !checksum_holds {
            return Err(TargetError::new(Problem::Damaged, "the piece arrived damaged"));
        }
        let mut state = self.state();
        let is_silent = damaged == Some(false);
        let own = (state.proof == Proof::Checksum && !is_silent).then(|| Crc64Nvme::of(&bytes));
        let (number, len) = (piece.number, piece.len);
        let (etag, version) = if let Some(upload_id) = &session.upload_id {
            let (is_opaque, count) = (state.opaque_etags, state.sent_parts.len());
            let etag =
                if is_opaque { format!("\"opaque-part-{count}\"") } else { format!("\"{md5}\"") };
            let upload = state.uploads.get_mut(upload_id).ok_or_else(|| missing("upload"))?;
            upload.parts.insert(number, (bytes, etag.clone()));
            (etag, None)
        } else {
            state.is_clear(session)?;
            let etag = etag_for(&state, &[md5], true);
            (etag.clone(), state.store(&session.object, bytes, etag))
        };
        state.sent_parts.push(number);
        self.arrived.notify_all();
        state.answers(Call::Send)?;
        let crc64nvme = piece.crc64nvme.or(own);
        Ok(PieceDone { number, len, md5: piece.md5, etag, crc64nvme, version })
    }

    fn finish(
        &self,
        session: &Session,
        pieces: &[PieceDone],
        crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError> {
        self.failing(Call::Finish)?;
        let mut state = self.state();
        let Some(upload_id) = &session.upload_id else {
            let only = pieces.first().ok_or_else(|| missing("object"))?;
            let (etag, version) = (Some(only.etag.clone()), only.version.clone());
            return Ok(RemoteRef { etag, version, ..RemoteRef::named(session.object.clone()) });
        };
        let upload = state.uploads.get(upload_id).ok_or_else(|| missing("upload"))?;
        let (mut bytes, mut md5s) = (Vec::new(), Vec::new());
        for piece in pieces {
            let held = upload.parts.get(&piece.number).filter(|(_, etag)| *etag == piece.etag);
            let (part, _) = held.ok_or_else(|| {
                TargetError::new(Problem::Rejected, "a part is not the one that was sent")
            })?;
            bytes.extend_from_slice(part);
            md5s.push(Md5::of(part));
        }
        if crc64nvme.is_some_and(|crc| crc != Crc64Nvme::of(&bytes)) {
            return Err(TargetError::new(
                Problem::Rejected,
                "the object's checksum is not the one sent",
            ));
        }
        state.is_clear(session)?;
        let etag = etag_for(&state, &md5s, false);
        let object = upload.object.clone();
        state.uploads.remove(upload_id);
        let version = state.store(&object, bytes, etag.clone());
        state.answers(Call::Finish)?;
        Ok(RemoteRef { etag: Some(etag), version, ..RemoteRef::named(object) })
    }

    fn abort(&self, session: &Session) -> Result<(), TargetError> {
        self.failing(Call::Abort)?;
        let upload_id = session.upload_id.as_ref().ok_or_else(|| missing("upload"))?;
        self.state().uploads.remove(upload_id).map(|_| ()).ok_or_else(|| missing("upload"))
    }

    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Unfinished>, TargetError> {
        let state = self.state();
        let object = object.map(|name| format!("{ROOT}/{name}"));
        Ok(state
            .uploads
            .iter()
            .filter(|(_, upload)| object.as_ref().is_none_or(|object| *object == upload.object))
            .map(|(upload_id, upload)| Unfinished {
                session: Session {
                    object: upload.object.clone(),
                    upload_id: Some(upload_id.clone()),
                    held: Vec::new(),
                    checksum: false,
                    over: None,
                },
                since: Some(upload.since),
            })
            .collect())
    }

    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        self.failing(Call::Stat)?;
        let state = self.state();
        let stat = state.stat(state.current(&remote.object).ok_or_else(|| missing("object"))?);
        let is_other = |(own, now): (&String, &String)| own != now;
        if remote.version.as_ref().zip(stat.version.as_ref()).is_some_and(is_other) {
            return Err(replaced());
        }
        Ok(stat)
    }

    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        self.failing(Call::Read)?;
        let state = self.state();
        let stored = state.current(&remote.object).ok_or_else(|| missing("object"))?;
        if remote.etag.as_ref().is_some_and(|etag| bare_etag(etag) != bare_etag(&stored.etag)) {
            return Err(replaced());
        }
        let start = usize::try_from(range.start).unwrap_or(usize::MAX).min(stored.bytes.len());
        let wanted = usize::try_from(range.len).unwrap_or(usize::MAX).min(into.len());
        let mut from = stored.bytes.get(start..).unwrap_or_default();
        from.read(into.get_mut(..wanted).unwrap_or_default())
            .map_err(|error| TargetError::new(Problem::Unreachable, error.to_string()))
    }

    fn free_name(&self, name: &str) -> Result<String, TargetError> {
        let mut state = self.state();
        if state.names != Names::Folder {
            state.given += 1;
            return Ok(marked(name, state.given));
        }
        names::free_among(&format!("{ROOT}/{name}"), |stem| {
            let own = format!("{stem}.");
            state.objects.keys().any(|there| there.starts_with(&own))
        })
    }

    fn names_objects(&self) -> bool {
        self.state().names == Names::Ids
    }

    fn is_once(&self, object: &str) -> bool {
        match self.state().names {
            Names::Once => names::is_once(object),
            Names::Ids => true,
            Names::Folder => false,
        }
    }

    fn retires(&self, object: &str) -> bool {
        self.is_once(object) || self.state().names == Names::Folder
    }

    fn may_go_on(&self, object: &str) -> bool {
        self.state().names == Names::Folder || names::is_once(object)
    }

    fn delete(&self, own: &Recorded) -> Result<(), TargetError> {
        self.failing(Call::Delete)?;
        let mut state = self.state();
        let under = state.objects.get(&own.object).map(Vec::as_slice).unwrap_or_default();
        let at = match &own.stat.version {
            Some(version) => under.iter().position(|one| one.version.as_ref() == Some(version)),
            None => under.len().checked_sub(1),
        };
        let one = at.and_then(|at| Some((at, under.get(at)?)));
        let (at, one) = one.ok_or_else(|| missing("object"))?;
        let is_once = state.names == Names::Ids || names::is_once(&own.object);
        if !is_once && !own.stat.matches(&state.stat(one)) {
            return Err(replaced());
        }
        if let Some(under) = state.objects.get_mut(&own.object) {
            under.remove(at);
        }
        state.objects.retain(|_, under| !under.is_empty());
        state.deleted += 1;
        state.answers(Call::Delete)
    }

    fn words(&self, start: &str) -> Result<Vec<Word>, TargetError> {
        let folder = format!("{ROOT}/");
        let word = |(object, under): (&String, &Vec<Stored>)| {
            let name = object.strip_prefix(&folder).filter(|own| own.starts_with(start))?;
            let (name, object) = (name.to_owned(), object.clone());
            Some(Word { name, object, written: under.last()?.written })
        };
        Ok(self.state().objects.iter().filter_map(word).collect())
    }

    fn deletes_many(&self) -> bool {
        self.state().many.is_some()
    }

    fn delete_many(&self, own: &[Recorded]) -> Vec<Result<(), TargetError>> {
        if let Some(many) = &mut self.state().many {
            many.push(own.len());
        }
        own.iter().map(|own| self.delete(own)).collect()
    }

    fn hang_up(&self) {
        self.state().hang_ups += 1;
    }
}

#[cfg(test)]
#[path = "fake_tests.rs"]
mod tests;
