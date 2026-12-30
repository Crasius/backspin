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
//! [`FakeTarget::sent_parts`] and [`FakeTarget::object`].

use std::collections::{BTreeMap, VecDeque};
use std::io::Read;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use super::{
    ByteRange, HeldPiece, ObjectPlan, Piece, PieceDone, Probe, Problem, Proof, RemoteRef,
    RemoteStat, Resume, Session, Target, TargetError, TargetTraits, Unfinished,
};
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

struct State {
    /// What its clock says.
    now: WallTime,
    objects: BTreeMap<String, Stored>,
    uploads: BTreeMap<String, Upload>,
    failures: VecDeque<(Call, TargetError)>,
    sent_parts: Vec<u32>,
    next_upload: u32,
    opaque_etags: bool,
    no_checksums: bool,
    proof: Proof,
    /// The next part arrives damaged; whether the target says what it got.
    damaged: Option<bool>,
    deleted: u32,
    hang_ups: u32,
}

struct Stored {
    bytes: Vec<u8>,
    etag: String,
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
            uploads: BTreeMap::new(),
            failures: VecDeque::new(),
            sent_parts: Vec::new(),
            next_upload: 0,
            opaque_etags: false,
            no_checksums: false,
            proof: Proof::Ahead,
            damaged: None,
            deleted: 0,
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

    /// Stores `bytes` as `object` (its full name), in place of what was there.
    pub fn put_object(&self, object: &str, bytes: &[u8]) {
        let mut state = self.state();
        let etag = etag_for(&state, &[Md5::of(bytes)], true);
        state.objects.insert(object.to_owned(), Stored { bytes: bytes.to_vec(), etag });
    }

    /// The bytes of `object` (its full name).
    pub fn object(&self, object: &str) -> Option<Vec<u8>> {
        self.state().objects.get(object).map(|stored| stored.bytes.clone())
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

    /// How often [`Target::delete`] and [`Target::hang_up`] were called.
    pub fn deleted(&self) -> u32 {
        self.state().deleted
    }

    pub fn hang_ups(&self) -> u32 {
        self.state().hang_ups
    }

    fn failing(&self, call: Call) -> Result<(), TargetError> {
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
        let is_sent = object.is_single() || state.proof == Proof::Ahead;
        let checksum = object.checksum && is_sent && !state.no_checksums;
        let clip = object.clip;
        let session =
            |upload_id, held| Session { object: name.clone(), upload_id, held, checksum, clip };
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
        if object.is_single() {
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
        let etag = format!("\"{md5}\"");
        if let Some(upload_id) = &session.upload_id {
            let upload = state.uploads.get_mut(upload_id).ok_or_else(|| missing("upload"))?;
            upload.parts.insert(piece.number, (bytes, etag.clone()));
        } else {
            let etag = etag_for(&state, &[md5], true);
            state.objects.insert(session.object.clone(), Stored { bytes, etag });
        }
        state.sent_parts.push(piece.number);
        self.arrived.notify_all();
        let crc64nvme = piece.crc64nvme.or(own);
        Ok(PieceDone { number: piece.number, len: piece.len, md5: piece.md5, etag, crc64nvme })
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
            let stored = state.objects.get(&session.object).ok_or_else(|| missing("object"))?;
            return Ok(RemoteRef {
                object: session.object.clone(),
                etag: Some(stored.etag.clone()),
            });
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
        let etag = etag_for(&state, &md5s, false);
        let object = upload.object.clone();
        state.uploads.remove(upload_id);
        state.objects.insert(object.clone(), Stored { bytes, etag: etag.clone() });
        Ok(RemoteRef { object, etag: Some(etag) })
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
                    clip: None,
                },
                since: Some(upload.since),
            })
            .collect())
    }

    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        self.failing(Call::Stat)?;
        let state = self.state();
        let stored = state.objects.get(&remote.object).ok_or_else(|| missing("object"))?;
        Ok(RemoteStat {
            size: ByteSize::from_bytes(u64::try_from(stored.bytes.len()).unwrap_or(u64::MAX)),
            etag: stored.etag.clone(),
            crc64nvme: (!state.no_checksums).then(|| Crc64Nvme::of(&stored.bytes)),
        })
    }

    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        self.failing(Call::Read)?;
        let state = self.state();
        let stored = state.objects.get(&remote.object).ok_or_else(|| missing("object"))?;
        if remote.etag.as_ref().is_some_and(|etag| bare_etag(etag) != bare_etag(&stored.etag)) {
            return Err(TargetError::new(Problem::Replaced, "the object was replaced"));
        }
        let start = usize::try_from(range.start).unwrap_or(usize::MAX).min(stored.bytes.len());
        let wanted = usize::try_from(range.len).unwrap_or(usize::MAX).min(into.len());
        let mut from = stored.bytes.get(start..).unwrap_or_default();
        from.read(into.get_mut(..wanted).unwrap_or_default())
            .map_err(|error| TargetError::new(Problem::Unreachable, error.to_string()))
    }

    fn delete(&self, remote: &RemoteRef) -> Result<(), TargetError> {
        self.failing(Call::Delete)?;
        let mut state = self.state();
        let is_other = |own: &String| {
            let found = state.objects.get(&remote.object);
            found.is_some_and(|found| bare_etag(&found.etag) != bare_etag(own))
        };
        if remote.etag.as_ref().is_some_and(is_other) {
            return Err(TargetError::new(Problem::Replaced, "another object took its place"));
        }
        state.deleted += 1;
        state.objects.remove(&remote.object).map(|_| ()).ok_or_else(|| missing("object"))
    }

    fn hang_up(&self) {
        self.state().hang_ups += 1;
    }
}
