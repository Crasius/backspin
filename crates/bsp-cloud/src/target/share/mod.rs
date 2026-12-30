//! A folder on a network share as a target: a UNC path (`\\nas\clips\backspin`) or a
//! mapped drive, reached through Windows' file calls with the user's access.
//!
//! # Objects
//! An object is a file under the target's folder: `<game folder>/<file name>` becomes
//! `<folder>\<game folder>\<file name>` (`super`, module doc, Names). A share has no prefix of
//! its own, so the full name a copy records is the name under the folder. A name that would
//! leave the folder (an empty part, `.` or `..`) is refused.
//!
//! # Never a half file under the final name
//! An upload writes a temp file beside its place, one of its own: `<file name>.bsppart-<upload id>`,
//! also for a file in one piece. [`Target::send`] writes each piece at its
//! offset past this PC's cache (`FILE_FLAG_NO_BUFFERING`), so what was written is at the share or
//! failed; [`Target::finish`] checks the temp file's length against the pieces, has the share put all
//! of it on its disk, once, and gives it its name (`publish`). So a stopped or crashed copy leaves
//! only a temp file, which its journal picks up again ([`Target::begin`] with the journal's id: the
//! parts the temp file holds, each read back and named by its checksum) or the sweep removes
//! ([`Target::unfinished`], [`Target::abort`]). Which names are a temp file's `unfinished` says, once
//! for all. A piece is held by its offset, which the part size of the upload's cut gives; the target
//! keeps the cut of each upload it began or resumed.
//!
//! # A name that is taken
//! The folder is the user's, and more than this add-on writes there: the app's move of clips, another
//! PC, the user. A new file gets a name no file there has with any extension, upper and lower case
//! alike, and the rename at the end replaces nothing: whatever came meanwhile stays
//! ([`Problem::Taken`]). A file that takes the place of another one does so only while that one is the
//! very file that is meant (Deleting, below). Two names may be one file, in other letters or as the
//! short name Windows gives a long one, so the files are compared ([`Target::is_one`]).
//!
//! # Deleting
//! From the look at a file to its end nobody can write to it or put another one in its place: it is
//! held open for that long and deleted through the same handle ([`HeldFile`]). It has to be the file
//! that was recorded:
//! - by which file it is, how long, and when it was changed last (`files::version_of`), which was
//!   recorded as its version; or
//! - where that differs, for a backup or a move to another disk changes it too, by all of its bytes,
//!   read back and held against the recorded sum.
//!
//! What goes by itself ([`Target::retire`]) also has to be the very file that was recorded, on its drive
//! and with its number there: the user may pick a backup of the folder or another drive, and the same
//! bytes there are another copy. So one without such a record, of an earlier build or in a folder whose
//! file system numbers no files, never goes by itself.
//!
//! A video goes only where the sidecar beside it names its clip ([`Target::names`]): without one, or
//! with one that does not read, it is somebody else's.
//!
//! # Proof
//! The CRC64NVME of what is written follows from its parts' own, and no MD5 is made
//! ([`Proof::Checksum`]). It stands in the place of the `ETag` too (`crc64nvme-<hex>`); a copy of an
//! earlier build has the `ETag` an S3 target gives the same bytes ([`crate::verify::expected_etag`]
//! over [`PartPlan::cut`]) and is held against that.
//! - **The look right after an upload** ([`Target::stat`] after [`Target::finish`]) is at the file's
//!   length and time. Every step of it was answered by the share and all of it flushed, and nothing is
//!   deleted because of this look.
//! - **Any other** reads the whole file back past Windows' cache, so what it sums up is what the share
//!   holds and not this PC's cached pages. So a video leaves this PC only after its copy was opened
//!   anew and read back whole, and a file changed since its copy was made is found then. It costs one
//!   read of the file over the network.
//!
//! **No conditional read.** A share cannot refuse a read of a replaced file the way S3's
//! `If-Match` does, so [`Target::read`] reads the file as it is. A file replaced on the share
//! after its copy was proven is caught by its size and by the proof that comes before any
//! removal, not by a read.
//!
//! # Access
//! By default Windows' own: the signed-in user, or what the user saved in Windows for that
//! server. With a [`ShareLogin`] the target connects the share (`\\server\share`) with it before
//! its first call (`crate::platform`, `connect_share`), and again after a call that found the
//! share unreachable or the access refused. A mapped drive has no share name to connect: its
//! login is Windows'.
//!
//! # The user's limits
//! What goes to another computer and what comes from it is paid for step by step as on a connection
//! (`crate::limit`, [`ShareTarget::held_to`]). A folder on this PC pays nothing.
//!
//! # Stopping
//! [`Target::hang_up`] ends every call in flight within one step of `files::STEP`: each call
//! notes the hang-ups when it starts and fails as [`Problem::Stopped`] when one came since.
//! Later calls run as before.
//!
//! # Errors
//! In the contract's classes by what the user can do (`errors`): the share or the folder
//! cannot be reached and the share is full are tried again later; refused access stops the
//! target until the user tests again; a missing object is [`Problem::Missing`], unless the
//! folder itself is gone, which is the share's trouble, not the object's.

mod errors;
mod files;
mod login;
mod publish;
mod unfinished;

pub use login::ShareLogin;

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use bsp_i18n::{Kept, Text, kept, text};
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;
use bsp_store::library::{FileIdentity, HeldFile};

use super::{
    ByteRange, HeldPiece, Hold, ObjectPlan, Piece, PieceDone, Probe, Problem, Proof, Recorded,
    RemoteRef, RemoteStat, Resume, Session, Sink, Target, TargetError, TargetTraits, Unfinished,
    names,
};
use crate::limit::Limits;
use crate::transfer::{PART_SIZE, PartPlan};
use crate::verify::{Crc64Nvme, bare_etag, expected_etag, md5_kind};
use errors::of_io;
use files::{Going, Named};

const DELETE: Text = text!("share.delete");

/// A file as it was written (module doc, Proof).
struct Made {
    own: Recorded,
    /// When the share says it was written last.
    modified: SystemTime,
}

/// A folder on a share (module doc).
pub struct ShareTarget {
    /// The folder, with `\` between its parts and none at its end.
    root: PathBuf,
    /// `\\server\share` of a UNC folder; `None` for a drive.
    share: Option<String>,
    login: Option<ShareLogin>,
    /// The login connected the share since it last failed.
    connected: AtomicBool,
    /// The least part of the transfer's cut ([`PART_SIZE`] in the product).
    part_size: u64,
    /// Hang-ups so far (module doc, Stopping).
    hang_ups: AtomicU64,
    /// The part size of each upload this target began or resumed, by its id.
    cuts: Mutex<HashMap<String, u64>>,
    /// The file the last `finish` made, for the look at it that follows.
    made: Mutex<Option<Made>>,
    /// The user's; none of its own holds a folder on this PC.
    limits: Limits,
}

impl std::fmt::Debug for ShareTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareTarget")
            .field("root", &self.root)
            .field("login", &self.login)
            .finish_non_exhaustive()
    }
}

impl ShareTarget {
    /// The folder `folder` as the user typed it, reached with `login` or Windows' own access;
    /// [`Problem::BadSetup`] for a folder that is neither a UNC path with a share nor a drive's
    /// path. Building it touches nothing.
    pub fn new(folder: &str, login: Option<ShareLogin>) -> Result<Self, TargetError> {
        let (root, share) = folder_of(folder)
            .ok_or_else(|| TargetError::new(Problem::BadSetup, text!("share.no_path")))?;
        Ok(Self {
            root,
            share,
            login,
            connected: AtomicBool::new(false),
            part_size: PART_SIZE,
            hang_ups: AtomicU64::new(0),
            cuts: Mutex::new(HashMap::new()),
            made: Mutex::default(),
            limits: Limits::default(),
        })
    }

    /// The same target under the user's `limits`, when it is on another computer (module doc, The
    /// user's limits).
    #[must_use]
    pub fn held_to(mut self, limits: &Limits) -> Self {
        if crate::platform::is_remote(&self.root) {
            self.limits = limits.clone();
        }
        self
    }

    /// The same target cutting proofs with `part_size`, which must be the transfer's (tests
    /// cut smaller).
    #[must_use]
    pub fn with_part_size(mut self, part_size: u64) -> Self {
        self.part_size = part_size.max(1);
        self
    }

    /// The folder as the target writes to it.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The bytes the user may still write in the folder.
    pub fn free_space(&self) -> Result<ByteSize, TargetError> {
        self.connect()?;
        crate::platform::free_space(&self.root)
            .map(ByteSize::from_bytes)
            .map_err(|error| self.failed(&error, text!("share.free_space")))
    }

    /// Connects the share with the login, once (module doc, Access).
    fn connect(&self) -> Result<(), TargetError> {
        let (Some(share), Some(login)) = (&self.share, &self.login) else { return Ok(()) };
        if self.connected.load(Ordering::Acquire) {
            return Ok(());
        }
        crate::platform::connect_share(share, login.user(), login.password())
            .map_err(|error| of_io(&error, kept!("share.connecting", share)))?;
        self.connected.store(true, Ordering::Release);
        Ok(())
    }

    /// `error` of a call that did `what`, in the contract's words (module doc, Errors). A
    /// missing file in a folder that is gone is the share's trouble; a share that cannot be
    /// reached or refuses is connected again before the next call.
    fn failed(&self, error: &io::Error, what: impl Into<Kept>) -> TargetError {
        let what = what.into();
        let mut failure = of_io(error, what.clone());
        if failure.problem == Problem::Missing && !self.root.is_dir() {
            let why = kept!("share.unreachable", folder = self.root.display().to_string());
            failure = TargetError::of_call(Problem::Unreachable, what, why);
        }
        if matches!(failure.problem, Problem::Unreachable | Problem::KeysRefused) {
            self.connected.store(false, Ordering::Release);
        }
        failure
    }

    /// The file of the object `name` (module doc, Objects).
    fn path_of(&self, name: &str) -> Result<PathBuf, TargetError> {
        let parts: Vec<&str> = name.split(['/', '\\']).collect();
        let safe = parts.iter().all(|part| !part.is_empty() && *part != "." && *part != "..");
        if !safe {
            let why = kept!("share.no_file_name", name = format!("{name:?}"));
            return Err(TargetError::new(Problem::Rejected, why));
        }
        Ok(parts.iter().fold(self.root.clone(), |path, part| path.join(part)))
    }

    /// The recorded file `own`, held so that nobody writes to it or takes its name (module doc,
    /// Deleting); [`Problem::Replaced`] when another one has the name.
    fn held_as(&self, own: &Recorded, what: Text) -> Result<HeldFile, TargetError> {
        self.held_if(own, what, |_file| true)
    }

    /// The same for a file that `may_be` it, which is asked before any of it is read back.
    fn held_if(
        &self,
        own: &Recorded,
        what: Text,
        may_be: impl Fn(&File) -> bool,
    ) -> Result<HeldFile, TargetError> {
        let path = self.path_of(&own.object)?;
        let failed = |error| self.failed(&error, what);
        let held = HeldFile::open(&path).map_err(failed)?;
        let len = held.file().metadata().map_err(failed)?.len();
        let may_be = len == own.stat.size.as_bytes() && may_be(held.file());
        let version = files::version_of(held.file()).filter(|_| may_be);
        let is_known = version.is_some() && version == own.stat.version;
        let is_it =
            is_known || may_be && own.stat.matches(&self.read_back(&path, Some(&own.stat.etag))?);
        if is_it {
            return Ok(held);
        }
        Err(TargetError::of_call(Problem::Replaced, what, text!("s3.replaced")))
    }

    /// What the file at `path` holds, all of it read back past Windows' cache (module doc, Proof),
    /// named the way `etag` is.
    fn read_back(&self, path: &Path, etag: Option<&str>) -> Result<RemoteStat, TargetError> {
        let failed = |error| self.failed(&error, text!("share.read_back"));
        let going = Going { limit: &self.limits.down, is_hung_up: &self.hung_up() };
        let file = File::open(path).map_err(failed)?;
        let version = files::version_of(&file);
        // A copy of an earlier build is named by the MD5s of its parts.
        let is_by_md5 = etag.is_some_and(|etag| md5_kind(&bare_etag(etag)));
        let size = ByteSize::from_bytes(file.metadata().map_err(failed)?.len());
        let plan = PartPlan::cut(size, self.part_size);
        let cut = is_by_md5.then(|| plan.part_size().as_bytes());
        let back = files::read_back(path, cut, &going)
            .map_err(|error| self.stepped(&error, text!("share.read_back")))?;
        let etag = if is_by_md5 {
            expected_etag(&back.parts, plan.is_single())
        } else {
            mark_of(back.crc64nvme)
        };
        let size = ByteSize::from_bytes(back.size);
        Ok(RemoteStat { size, etag, crc64nvme: Some(back.crc64nvme), version })
    }

    /// Whether the target hung up since now.
    fn hung_up(&self) -> impl Fn() -> bool + '_ {
        let before = self.hang_ups.load(Ordering::Acquire);
        move || self.hang_ups.load(Ordering::Acquire) != before
    }

    /// `error` of a step; a hang-up is [`Problem::Stopped`].
    fn stepped(&self, error: &io::Error, what: impl Into<Kept>) -> TargetError {
        if error.kind() == io::ErrorKind::Interrupted {
            return TargetError::stopped(what);
        }
        self.failed(error, what)
    }

    fn cuts(&self) -> MutexGuard<'_, HashMap<String, u64>> {
        self.cuts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn made(&self) -> MutexGuard<'_, Option<Made>> {
        self.made.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The temp file of `session`, the offset of its piece `number`, and whether pieces are whole
    /// pages, but for the file's end, so they may go past the cache.
    fn piece_place(
        &self,
        session: &Session,
        number: u32,
    ) -> Result<(PathBuf, u64, bool), TargetError> {
        let (temp, id) = self.temp_of(session)?;
        let cut = self
            .cuts()
            .get(id)
            .copied()
            .ok_or_else(|| TargetError::new(Problem::Missing, text!("share.not_begun")))?;
        let offset = u64::from(number.saturating_sub(1)).saturating_mul(cut);
        Ok((temp, offset, offset == 0 || files::is_in_pages(cut)))
    }

    /// The temp file of `session` and its upload's id.
    fn temp_of<'s>(&self, session: &'s Session) -> Result<(PathBuf, &'s str), TargetError> {
        let id = session.upload_id.as_deref();
        let id = id.ok_or_else(|| TargetError::new(Problem::Missing, text!("share.not_begun")))?;
        Ok((unfinished::temp_of(&self.path_of(&session.object)?, id), id))
    }

    /// The parts the temp file of upload `id` holds, read back (module doc).
    fn held(&self, temp: &Path, object: &ObjectPlan) -> Result<Vec<HeldPiece>, TargetError> {
        let plan = PartPlan::with_part_size(object.size, object.part_size.as_bytes())
            .ok_or_else(|| TargetError::new(Problem::Rejected, text!("share.no_cut")))?;
        let going = Going { limit: &self.limits.down, is_hung_up: &self.hung_up() };
        let mut held = Vec::new();
        for number in 1..=plan.count() {
            let Some(range) = plan.part(number) else { break };
            match files::crc_of_range(temp, (range.start, range.len), &going) {
                Ok(Some(crc)) => {
                    held.push(HeldPiece { number, len: range.len, etag: mark_of(crc) });
                }
                Ok(None) => break,
                Err(error) => return Err(self.stepped(&error, text!("share.read_unfinished"))),
            }
        }
        Ok(held)
    }
}

/// What names the bytes of a file in the place of an `ETag`: their checksum, and that it is one.
fn mark_of(crc64nvme: u64) -> String {
    format!("crc64nvme-{crc64nvme:016x}")
}

/// The folder and its share of what the user typed (module doc, Access): `\` for `/`, no `\`
/// at the end; a drive's root keeps its own.
fn folder_of(typed: &str) -> Option<(PathBuf, Option<String>)> {
    let text = typed.trim().replace('/', "\\");
    if let Some(rest) = text.strip_prefix("\\\\") {
        let parts: Vec<&str> = rest.split('\\').filter(|part| !part.is_empty()).collect();
        let (server, share) = (parts.first()?, parts.get(1)?);
        if parts.iter().any(|part| *part == "." || *part == "..") {
            return None;
        }
        let root = format!("\\\\{}", parts.join("\\"));
        return Some((PathBuf::from(root), Some(format!("\\\\{server}\\{share}"))));
    }
    let mut chars = text.chars();
    let (letter, colon) = (chars.next()?, chars.next()?);
    if !letter.is_ascii_alphabetic() || colon != ':' {
        return None;
    }
    let rest = chars.as_str().trim_matches('\\');
    let root = if rest.is_empty() { format!("{letter}:\\") } else { format!("{letter}:\\{rest}") };
    Some((PathBuf::from(root), None))
}

impl Target for ShareTarget {
    /// The checksum of what is written follows from the parts', and the file is held against it.
    fn proof(&self) -> Proof {
        Proof::Checksum
    }

    /// Every folder of an add-on goes by one id.
    fn place(&self) -> Option<String> {
        Some(self.root.to_string_lossy().into_owned())
    }

    fn traits(&self) -> TargetTraits {
        TargetTraits {
            reads_ranges: true,
            proves_copy: true,
            keeps_bytes: true,
            resumes: true,
            needs_sign_in: false,
            daily_count: false,
        }
    }

    /// The folder answers, a file can be written, read back past the cache and removed there
    /// (module doc). A file that cannot be removed passes with `can_delete: false`.
    fn check(&self) -> Result<Probe, TargetError> {
        self.connect()?;
        let folder = &self.root.display().to_string();
        match std::fs::metadata(&self.root) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(TargetError::new(Problem::BadSetup, kept!("share.no_folder", folder)));
            }
            Err(error) if errors::problem_of(&error) == Problem::Missing => {
                return Err(TargetError::new(
                    Problem::Unreachable,
                    kept!("share.not_found", folder),
                ));
            }
            Err(error) => return Err(self.failed(&error, kept!("share.opening", folder))),
        }
        let probe = self.root.join(format!(".backspin-test-{}.tmp", names::new_id()?));
        let bytes: Vec<u8> = (0..=255_u8).cycle().take(64 << 10).collect();
        let is_hung_up = &self.hung_up();
        let (up, down) = (&*self.limits.up, &*self.limits.down);
        let len = bytes.len() as u64;
        let written = files::open_for_piece(&probe, true, true).and_then(|file| {
            let going = Going { limit: up, is_hung_up };
            files::write_piece((&file, true), 0, len, &mut bytes.as_slice(), &going)?;
            drop(file);
            files::finish(&probe, len).map(drop)
        });
        if let Err(error) = written {
            let _left = std::fs::remove_file(&probe);
            let mut failure = self.stepped(&error, kept!("share.writing_test", folder));
            if failure.problem == Problem::KeysRefused {
                failure.what = kept!("share.may_not_write", folder, error = error.to_string());
            }
            return Err(failure);
        }
        let going = Going { limit: down, is_hung_up };
        let read = files::read_back(&probe, None, &going);
        let can_delete = std::fs::remove_file(&probe).is_ok();
        match read {
            Ok(back) if back.size == len && back.crc64nvme == Crc64Nvme::of(&bytes) => {
                Ok(Probe { can_delete, stores_crc64nvme: true, proof: self.proof() })
            }
            Ok(_) => Err(TargetError::new(Problem::Damaged, kept!("share.test_differs", folder))),
            Err(error) => Err(self.stepped(&error, kept!("share.reading_test", folder))),
        }
    }

    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        self.connect()?;
        let place = self.path_of(&object.name)?;
        if !self.root.is_dir() {
            let folder = self.root.display().to_string();
            return Err(TargetError::new(Problem::Unreachable, kept!("share.gone", folder)));
        }
        let session = |upload_id: Option<String>, held| Session {
            object: object.name.clone(),
            upload_id,
            held,
            checksum: object.checksum,
            over: object.over.clone(),
        };
        if let Some(resume) = resume {
            let temp = unfinished::temp_of(&place, &resume.upload_id);
            if !temp.is_file() {
                return Err(TargetError::new(Problem::Missing, text!("share.unfinished_gone")));
            }
            self.cuts().insert(resume.upload_id.clone(), object.part_size.as_bytes());
            let held = self.held(&temp, object)?;
            return Ok(session(Some(resume.upload_id.clone()), held));
        }
        if let Some(folder) = place.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|error| self.failed(&error, text!("share.make_folder")))?;
        }
        let id = names::new_id()?;
        files::open_for_piece(&unfinished::temp_of(&place, &id), true, false)
            .map_err(|error| self.failed(&error, text!("share.start")))?;
        self.cuts().insert(id.clone(), object.part_size.as_bytes());
        Ok(session(Some(id), Vec::new()))
    }

    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        let going = Going { limit: &self.limits.up, is_hung_up: &self.hung_up() };
        let (temp, offset, is_direct) = self.piece_place(session, piece.number)?;
        if !temp.is_file() {
            return Err(TargetError::new(Problem::Missing, text!("share.unfinished_gone")));
        }
        let what = || kept!("share.writing_part", part = piece.number);
        let file = files::open_for_piece(&temp, false, is_direct)
            .map_err(|error| self.failed(&error, what()))?;
        let crc = files::write_piece((&file, is_direct), offset, piece.len, piece.body, &going)
            .map_err(|error| self.stepped(&error, what()))?;
        if piece.crc64nvme.is_some_and(|sent| sent != crc) {
            let why = text!("share.damaged");
            return Err(TargetError::of_call(Problem::Damaged, what(), why));
        }
        Ok(PieceDone {
            number: piece.number,
            len: piece.len,
            // The checksum names it, not this.
            md5: None,
            etag: mark_of(crc),
            crc64nvme: Some(crc),
            version: None,
        })
    }

    fn finish(
        &self,
        session: &Session,
        pieces: &[PieceDone],
        _crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError> {
        let (temp, id) = self.temp_of(session)?;
        let in_order = pieces.iter().zip(1..).all(|(piece, number)| piece.number == number);
        let sent: u64 = pieces.iter().map(|piece| piece.len).sum();
        let finished = files::finish(&temp, sent)
            .map_err(|error| self.failed(&error, text!("share.finish")))?;
        let own = match finished {
            Ok(own) if in_order => own,
            other => {
                let held = other.err().unwrap_or(sent);
                let why = kept!("share.other_size", held, sent);
                return Err(TargetError::of_call(Problem::Damaged, text!("share.finish"), why));
            }
        };
        let made = publish::publish(self, own, (session, pieces))?;
        self.cuts().remove(id);
        let RemoteStat { etag, version, .. } = made.own.stat.clone();
        let object = session.object.clone();
        *self.made() = Some(made);
        Ok(RemoteRef { object, etag: Some(etag), version })
    }

    fn abort(&self, session: &Session) -> Result<(), TargetError> {
        let (temp, id) = self.temp_of(session)?;
        std::fs::remove_file(&temp).map_err(|error| self.failed(&error, text!("share.remove")))?;
        self.cuts().remove(id);
        Ok(())
    }

    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Unfinished>, TargetError> {
        self.connect()?;
        unfinished::all(self, object)
    }

    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        self.connect()?;
        let path = self.path_of(&remote.object)?;
        let found = std::fs::metadata(&path);
        let found = found.map_err(|error| self.failed(&error, text!("share.read")))?;
        let made = self.made().take_if(|made| made.own.object == remote.object);
        let is_as_made = |made: &Made| {
            made.own.stat.size.as_bytes() == found.len()
                && found.modified().is_ok_and(|now| now == made.modified)
        };
        if let Some(made) = made.filter(is_as_made) {
            return Ok(made.own.stat);
        }
        self.read_back(&path, remote.etag.as_deref())
    }

    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        self.connect()?;
        let path = self.path_of(&remote.object)?;
        let going = Going { limit: &self.limits.down, is_hung_up: &self.hung_up() };
        let file = File::open(&path).map_err(|error| self.failed(&error, text!("share.open")))?;
        let failed = |error| self.stepped(&error, text!("share.read"));
        let len = file.metadata().map_err(failed)?.len();
        if range.start >= len {
            return Err(TargetError::new(Problem::PastEnd, text!("share.past_end")));
        }
        let want = usize::try_from(range.len).unwrap_or(usize::MAX).min(into.len());
        let into = into.get_mut(..want).unwrap_or_default();
        files::read_at(&file, range.start, into, &going).map_err(failed)
    }

    fn fetch(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut dyn Sink,
    ) -> Result<u64, TargetError> {
        self.connect()?;
        let path = self.path_of(&remote.object)?;
        let going = Going { limit: &self.limits.down, is_hung_up: &self.hung_up() };
        let file = File::open(&path).map_err(|error| self.failed(&error, text!("share.open")))?;
        let (mut at, end) = (range.start, range.start.saturating_add(range.len));
        while at < end {
            let room = into.room();
            let want = usize::try_from(end - at).unwrap_or(usize::MAX).min(room.len());
            let read = files::read_at(&file, at, room.get_mut(..want).unwrap_or_default(), &going);
            let read = read.map_err(|error| self.stepped(&error, text!("share.read")))?;
            if read == 0 {
                break;
            }
            let taken = into.came(read);
            taken.map_err(|_told_by_the_sink| TargetError::stopped(text!("share.read")))?;
            at += u64::try_from(read).unwrap_or(0);
        }
        Ok(at - range.start)
    }

    fn free_name(&self, name: &str) -> Result<String, TargetError> {
        self.connect()?;
        let place = self.path_of(name)?;
        let folder = place.parent().unwrap_or(&self.root);
        let lying = match files::names_in(folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound && self.root.is_dir() => {
                return Ok(name.to_owned());
            }
            lying => lying.map_err(|error| self.failed(&error, text!("share.list_folder")))?,
        };
        names::free_among(name, |stem| {
            let file = stem.rsplit_once('/').map_or(stem, |(_, file)| file);
            let own = format!("{}.", file.to_lowercase());
            lying.iter().any(|there| there.starts_with(&own))
        })
    }

    /// By the sidecar beside it (module doc, Deleting). A video that is gone is nobody's.
    fn names(&self, video: &str, clip: ClipId) -> Result<bool, TargetError> {
        self.connect()?;
        let video = self.path_of(video)?;
        let failed = |error| self.failed(&error, text!("share.read"));
        match std::fs::read(video.with_extension("json")) {
            Ok(own) if serde_json::from_slice(&own).is_ok_and(|own: Named| own.id == clip) => {
                Ok(true)
            }
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(failed(error)),
            _ => Ok(!video.try_exists().map_err(failed)?),
        }
    }

    fn is_one(&self, one: &str, other: &str) -> Result<bool, TargetError> {
        self.connect()?;
        let which = |name| match FileIdentity::at(&self.path_of(name)?) {
            Ok(own) => Ok(Some(own)),
            Err(error) if errors::problem_of(&error) == Problem::Missing => Ok(None),
            Err(error) => Err(self.failed(&error, text!("share.read"))),
        };
        let (one, other) = (which(one)?, which(other)?);
        Ok(one.is_some() && one == other)
    }

    /// As for a delete (module doc, Deleting): the file that was recorded is not read again.
    fn hold(&self, own: &Recorded) -> Result<Option<Hold>, TargetError> {
        self.connect()?;
        match self.held_as(own, text!("share.read")) {
            Ok(held) => Ok(Some(Hold { _file: Some(held) })),
            Err(error) if matches!(error.problem, Problem::Missing | Problem::Replaced) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn delete(&self, own: &Recorded) -> Result<(), TargetError> {
        self.connect()?;
        self.held_as(own, DELETE)?.delete().map_err(|error| self.failed(&error, DELETE))
    }

    /// Any may: what goes is told by the very file it is, not by its name.
    fn retires(&self, _object: &str) -> bool {
        true
    }

    fn retire(&self, own: &Recorded) -> Result<(), TargetError> {
        self.connect()?;
        let held = self.held_if(own, DELETE, |file| files::is_of(file, own))?;
        held.delete().map_err(|error| self.failed(&error, DELETE))
    }

    fn hang_up(&self) {
        self.hang_ups.fetch_add(1, Ordering::AcqRel);
        self.limits.wake();
    }
}

#[cfg(test)]
mod share_measure;
#[cfg(test)]
mod tests;
