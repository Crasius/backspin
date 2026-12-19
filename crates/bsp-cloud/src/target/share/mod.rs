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
//! An upload writes a temp file beside its place: `<file name>.bsppart-<upload id>`, or
//! `<file name>.bsppart` for a file in one piece. [`Target::send`] writes each piece at its
//! offset with `FILE_FLAG_WRITE_THROUGH` and flushes it; [`Target::finish`] checks the temp
//! file's length against the pieces and renames it over the final name. So a stopped or
//! crashed copy leaves only a temp file, which its journal picks up again
//! ([`Target::begin`] with the journal's id: the parts the temp file holds, each read back and
//! named by its MD5, the `ETag` S3 gives a part) or the sweep removes ([`Target::unfinished`],
//! [`Target::abort`]). A piece is held by its offset, which the part size of the upload's cut
//! gives; the target keeps the cut of each upload it began or resumed.
//!
//! # Proof
//! [`Target::stat`] reads the whole file back past Windows' cache (`FILE_FLAG_NO_BUFFERING`),
//! so what it hashes is what the share holds and not this PC's cached pages, and answers its
//! size, the `ETag` an S3 target gives the same bytes cut the same way
//! ([`crate::verify::expected_etag`] over [`PartPlan::cut`] with the target's part size, the
//! transfer's) and its CRC64NVME. [`crate::verify::judge`] holds that against what was sent as
//! for S3. A proof costs one read of the file over the network.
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

pub use login::ShareLogin;

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use bsp_model::units::ByteSize;

use super::{
    ByteRange, HeldPiece, ObjectPlan, Piece, PieceDone, Probe, Problem, RemoteRef, RemoteStat,
    Resume, Session, Target, TargetError, TargetTraits,
};
use crate::transfer::{PART_SIZE, PartPlan};
use crate::verify::{Md5, expected_etag};
use errors::of_io;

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
        let (root, share) = folder_of(folder).ok_or_else(|| {
            TargetError::new(
                Problem::BadSetup,
                "the folder must be a network path like \\\\server\\share\\folder or a drive's \
                 folder like Z:\\clips",
            )
        })?;
        Ok(Self {
            root,
            share,
            login,
            connected: AtomicBool::new(false),
            part_size: PART_SIZE,
            hang_ups: AtomicU64::new(0),
            cuts: Mutex::new(HashMap::new()),
        })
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
            .map_err(|error| self.failed(&error, "Reading the free space"))
    }

    /// Connects the share with the login, once (module doc, Access).
    fn connect(&self) -> Result<(), TargetError> {
        let (Some(share), Some(login)) = (&self.share, &self.login) else { return Ok(()) };
        if self.connected.load(Ordering::Acquire) {
            return Ok(());
        }
        crate::platform::connect_share(share, login.user(), login.password())
            .map_err(|error| of_io(&error, &format!("Connecting {share}")))?;
        self.connected.store(true, Ordering::Release);
        Ok(())
    }

    /// `error` of a call that did `what`, in the contract's words (module doc, Errors). A
    /// missing file in a folder that is gone is the share's trouble; a share that cannot be
    /// reached or refuses is connected again before the next call.
    fn failed(&self, error: &io::Error, what: &str) -> TargetError {
        let mut failure = of_io(error, what);
        if failure.problem == Problem::Missing && !self.root.is_dir() {
            failure = TargetError::new(
                Problem::Unreachable,
                format!("{what}: the folder {} cannot be reached", self.root.display()),
            );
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
            return Err(TargetError::new(Problem::Rejected, format!("{name:?} is no file name")));
        }
        Ok(parts.iter().fold(self.root.clone(), |path, part| path.join(part)))
    }

    /// What a call that started after `hung_ups` hang-ups checks before each step.
    fn go_on(&self, hung_ups: u64) -> impl Fn() -> io::Result<()> + '_ {
        move || {
            if self.hang_ups.load(Ordering::Acquire) == hung_ups {
                Ok(())
            } else {
                Err(io::Error::new(io::ErrorKind::Interrupted, "the target hung up"))
            }
        }
    }

    /// `error` of a step; a hang-up is [`Problem::Stopped`].
    fn stepped(&self, error: &io::Error, what: &str) -> TargetError {
        if error.kind() == io::ErrorKind::Interrupted {
            return TargetError::new(Problem::Stopped, format!("{what}: stopped"));
        }
        self.failed(error, what)
    }

    fn cuts(&self) -> MutexGuard<'_, HashMap<String, u64>> {
        self.cuts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The temp file of `session` and the offset of its piece `number`.
    fn piece_place(&self, session: &Session, number: u32) -> Result<(PathBuf, u64), TargetError> {
        let place = self.path_of(&session.object)?;
        let Some(id) = &session.upload_id else {
            return Ok((files::temp_of(&place, None), 0));
        };
        let cut = self.cuts().get(id).copied().ok_or_else(|| {
            TargetError::new(Problem::Missing, "the upload was not begun on this target")
        })?;
        let offset = u64::from(number.saturating_sub(1)).saturating_mul(cut);
        Ok((files::temp_of(&place, Some(id)), offset))
    }

    /// The parts the temp file of upload `id` holds, read back (module doc).
    fn held(&self, temp: &Path, object: &ObjectPlan) -> Result<Vec<HeldPiece>, TargetError> {
        let plan = PartPlan::with_part_size(object.size, object.part_size.as_bytes())
            .ok_or_else(|| TargetError::new(Problem::Rejected, "the upload's cut is no cut"))?;
        let mut held = Vec::new();
        for number in 1..=plan.count() {
            let Some(range) = plan.part(number) else { break };
            match files::md5_of_range(temp, range.start, range.len) {
                Ok(Some(md5)) => {
                    held.push(HeldPiece { number, len: range.len, etag: md5.to_string() });
                }
                Ok(None) => break,
                Err(error) => return Err(self.failed(&error, "Reading the unfinished copy")),
            }
        }
        Ok(held)
    }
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
        let root = self.root.display();
        match std::fs::metadata(&self.root) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(TargetError::new(Problem::BadSetup, format!("{root} is no folder")));
            }
            Err(error) if errors::problem_of(&error) == Problem::Missing => {
                let why = format!("The folder {root} was not found");
                return Err(TargetError::new(Problem::Unreachable, why));
            }
            Err(error) => return Err(self.failed(&error, &format!("Opening {root}"))),
        }
        let probe = self.root.join(format!(".backspin-test-{}.tmp", files::new_id()));
        let bytes: Vec<u8> = (0..=255_u8).cycle().take(64 << 10).collect();
        let go_on = self.go_on(self.hang_ups.load(Ordering::Acquire));
        let written = files::open_for_piece(&probe, true).and_then(|mut file| {
            let len = bytes.len() as u64;
            files::write_piece(&mut file, 0, len, &mut bytes.as_slice(), &go_on)
        });
        if let Err(error) = written {
            let _left = std::fs::remove_file(&probe);
            let mut failure = self.stepped(&error, &format!("Writing a test file to {root}"));
            if failure.problem == Problem::KeysRefused {
                failure.what = format!("Windows may not write to {root}: {error}");
            }
            return Err(failure);
        }
        let read = files::read_back(&probe, bytes.len() as u64, &go_on);
        let can_delete = std::fs::remove_file(&probe).is_ok();
        match read {
            Ok(back) if back.parts == [Md5::of(&bytes)] => {
                Ok(Probe { can_delete, stores_crc64nvme: true })
            }
            Ok(_) => Err(TargetError::new(
                Problem::Damaged,
                format!("The test file read back from {root} differs from what was written"),
            )),
            Err(error) => Err(self.stepped(&error, &format!("Reading the test file in {root}"))),
        }
    }

    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        self.connect()?;
        let place = self.path_of(&object.name)?;
        if !self.root.is_dir() {
            let root = self.root.display();
            let why = format!("the folder {root} cannot be reached or is gone");
            return Err(TargetError::new(Problem::Unreachable, why));
        }
        let session = |upload_id: Option<String>, held| Session {
            object: object.name.clone(),
            upload_id,
            held,
            checksum: object.checksum,
        };
        if let Some(resume) = resume {
            let temp = files::temp_of(&place, Some(&resume.upload_id));
            if !temp.is_file() {
                return Err(TargetError::new(Problem::Missing, "the unfinished copy is gone"));
            }
            self.cuts().insert(resume.upload_id.clone(), object.part_size.as_bytes());
            let held = self.held(&temp, object)?;
            return Ok(session(Some(resume.upload_id.clone()), held));
        }
        if let Some(folder) = place.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|error| self.failed(&error, "Making the clip's folder"))?;
        }
        let id = (!object.is_single()).then(files::new_id);
        let temp = files::temp_of(&place, id.as_deref());
        files::open_for_piece(&temp, true)
            .map_err(|error| self.failed(&error, "Starting the copy"))?;
        if let Some(id) = &id {
            self.cuts().insert(id.clone(), object.part_size.as_bytes());
        }
        Ok(session(id, Vec::new()))
    }

    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        let go_on = self.go_on(self.hang_ups.load(Ordering::Acquire));
        let (temp, offset) = self.piece_place(session, piece.number)?;
        if !temp.is_file() {
            return Err(TargetError::new(Problem::Missing, "the unfinished copy is gone"));
        }
        let what = format!("Writing part {}", piece.number);
        let mut file =
            files::open_for_piece(&temp, false).map_err(|error| self.failed(&error, &what))?;
        let (md5, crc) = files::write_piece(&mut file, offset, piece.len, piece.body, &go_on)
            .map_err(|error| self.stepped(&error, &what))?;
        let crc_differs = piece.crc64nvme.is_some_and(|sent| sent != crc);
        if md5 != piece.md5 || crc_differs {
            return Err(TargetError::new(Problem::Damaged, format!("{what}: it arrived damaged")));
        }
        Ok(PieceDone {
            number: piece.number,
            len: piece.len,
            md5,
            etag: md5.to_string(),
            crc64nvme: piece.crc64nvme,
        })
    }

    fn finish(
        &self,
        session: &Session,
        pieces: &[PieceDone],
        _crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError> {
        let place = self.path_of(&session.object)?;
        let temp = files::temp_of(&place, session.upload_id.as_deref());
        let held = match std::fs::metadata(&temp) {
            Ok(meta) => meta.len(),
            Err(error) => return Err(self.failed(&error, "Finishing the copy")),
        };
        let in_order = pieces.iter().zip(1..).all(|(piece, number)| piece.number == number);
        let sent: u64 = pieces.iter().map(|piece| piece.len).sum();
        if !in_order || sent != held {
            let why = format!("Finishing the copy: the share holds {held} bytes, the parts {sent}");
            return Err(TargetError::new(Problem::Damaged, why));
        }
        std::fs::rename(&temp, &place)
            .map_err(|error| self.failed(&error, "Giving the copy its name"))?;
        if let Some(id) = &session.upload_id {
            self.cuts().remove(id);
        }
        let md5s: Vec<Md5> = pieces.iter().map(|piece| piece.md5).collect();
        let etag = expected_etag(&md5s, session.upload_id.is_none());
        Ok(RemoteRef { object: session.object.clone(), etag: Some(etag) })
    }

    fn abort(&self, session: &Session) -> Result<(), TargetError> {
        let place = self.path_of(&session.object)?;
        let temp = files::temp_of(&place, session.upload_id.as_deref());
        std::fs::remove_file(&temp).map_err(|error| self.failed(&error, "Removing the copy"))?;
        if let Some(id) = &session.upload_id {
            self.cuts().remove(id);
        }
        Ok(())
    }

    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Session>, TargetError> {
        self.connect()?;
        let folders: Vec<PathBuf> = if let Some(name) = object {
            self.path_of(name)?.parent().map(Path::to_path_buf).into_iter().collect()
        } else {
            let listed = std::fs::read_dir(&self.root)
                .map_err(|error| self.failed(&error, "Listing the folder"))?;
            let mut folders = vec![self.root.clone()];
            for entry in listed.flatten() {
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    folders.push(entry.path());
                }
            }
            folders
        };
        let wanted = object.map(|name| self.path_of(name)).transpose()?;
        let mut sessions = Vec::new();
        for folder in folders {
            let found = match files::unfinished_in(&folder) {
                Ok(found) => found,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(self.failed(&error, "Listing the unfinished copies")),
            };
            for (place, id) in found {
                if wanted.as_ref().is_some_and(|wanted| *wanted != place) {
                    continue;
                }
                let Ok(relative) = place.strip_prefix(&self.root) else { continue };
                let parts: Vec<String> =
                    relative.iter().map(|part| part.to_string_lossy().into_owned()).collect();
                sessions.push(Session {
                    object: parts.join("/"),
                    upload_id: Some(id),
                    held: Vec::new(),
                    checksum: false,
                });
            }
        }
        Ok(sessions)
    }

    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        self.connect()?;
        let path = self.path_of(&remote.object)?;
        let go_on = self.go_on(self.hang_ups.load(Ordering::Acquire));
        let size = std::fs::metadata(&path)
            .map_err(|error| self.failed(&error, "Reading the copy"))?
            .len();
        let plan = PartPlan::cut(ByteSize::from_bytes(size), self.part_size);
        let back = files::read_back(&path, plan.part_size().as_bytes(), &go_on)
            .map_err(|error| self.stepped(&error, "Reading the copy back"))?;
        Ok(RemoteStat {
            size: ByteSize::from_bytes(back.size),
            etag: expected_etag(&back.parts, plan.is_single()),
            crc64nvme: Some(back.crc64nvme),
        })
    }

    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        self.connect()?;
        let path = self.path_of(&remote.object)?;
        let file = File::open(&path).map_err(|error| self.failed(&error, "Opening the copy"))?;
        let len = file.metadata().map_err(|error| self.failed(&error, "Reading the copy"))?.len();
        if range.start >= len {
            return Err(TargetError::new(Problem::PastEnd, "the read starts past the copy's end"));
        }
        let want = usize::try_from(range.len).unwrap_or(usize::MAX).min(into.len());
        let into = into.get_mut(..want).unwrap_or_default();
        files::read_at(&file, range.start, into)
            .map_err(|error| self.failed(&error, "Reading the copy"))
    }

    fn delete(&self, remote: &RemoteRef) -> Result<(), TargetError> {
        self.connect()?;
        let path = self.path_of(&remote.object)?;
        std::fs::remove_file(&path).map_err(|error| self.failed(&error, "Deleting the copy"))
    }

    fn hang_up(&self) {
        self.hang_ups.fetch_add(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests;
