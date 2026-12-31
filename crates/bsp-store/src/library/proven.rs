//! What is deleted, moved or put in a place is the very file that was meant. Losing a clip is the
//! worst Backspin can do, and a path proves nothing: the user renames a clip and gives its old name
//! to another one, and a worker comes back to it a minute later.
//!
//! - **A file that was proven** stays what it is while it is held ([`HeldFile`]): others read it,
//!   nobody writes it, replaces it or takes its name. What is found out of it, a sum or an id, is
//!   true until it is let go, and it gets another name or goes through the same hold. What only leads to
//!   another file, a symbolic link, is never held: deleting it would take that one.
//! - **The file the user saw** is known by its number and by what was in it ([`KnownFile`]). Each clip that
//!   is read says which files it was read with ([`ClipFiles`]).
//! - **Whose the files under a name are** ([`HeldClip`]) is decided under the clip's lock from what
//!   the disk says now: the id in the sidecar. There are three answers, yes, no and "cannot tell"
//!   ([`NotProven`]), and only a yes lets anybody touch a file. A sidecar that somebody has open, or
//!   that a later Backspin wrote in a way this one does not read, is no "no".
//! - **Who only reads** ([`while_it_stays`]) holds the lock and no file: a player that has the video open in
//!   its own way is in nobody's way then.
//! - **A file without an id of its own** (a video, a picture, an input track) is told by what it is:
//!   as long as a program lives by its number ([`FileIdentity`]), and after it died by its length and its
//!   last write ([`Noted`]). So what it left between two files can be ended ([`under_way`]). Neither is a
//!   proof after a death: nothing is deleted by them, only moved.

mod under_way;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::{error, fmt};

use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Storage::FileSystem::{DELETE, FILE_SHARE_READ};

use super::ClipEntry;
use super::input::input_path;
use super::lock::ClipLock;
use super::scan::{self, of_video};
use crate::{at_path, platform};

pub use under_way::end_nameless;
pub(super) use under_way::{
    UnderWay, Version, end_all, end_of, end_rename_of, is_note, is_one_file,
};

/// Which file one is, whatever it is called: two of these are equal only when they are of one file. What
/// was written into it since is not in it (`Noted`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileIdentity {
    /// Its volume and its number there, which it keeps for its life.
    Number { volume: u32, number: u64 },
    /// Where the file system gives no lasting numbers (FAT, exFAT): what a rename leaves as it is.
    Looks { volume: u32, len: u64, created: u64, written: u64 },
}

impl FileIdentity {
    pub fn of(file: &File) -> io::Result<Self> {
        Ok(Self::from(file, &platform::file_facts(file)?))
    }

    fn from(file: &File, facts: &platform::FileFacts) -> Self {
        let platform::FileFacts { volume, number, len, created, written } = *facts;
        match number.filter(|_| platform::has_lasting_numbers(file)) {
            Some(number) => Self::Number { volume, number },
            None => Self::Looks { volume, len, created, written },
        }
    }

    /// Its volume.
    const fn volume(self) -> u32 {
        match self {
            Self::Number { volume, .. } | Self::Looks { volume, .. } => volume,
        }
    }

    /// The one of the file at `path`, which stands in nobody's way for it.
    pub fn at(path: &Path) -> io::Result<Self> {
        Self::of(&platform::open_to_ask(path)?)
    }
}

/// A file as it was written down: how long it was and when it was written last. A rename leaves both
/// as they are, and so does a copy to another drive, where the numbers are others. A write into it
/// changes them, and then nobody knows whether it is still what was noted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Noted {
    pub len: u64,
    pub written: u64,
}

impl Noted {
    pub fn of(file: &File) -> io::Result<Self> {
        let platform::FileFacts { len, written, .. } = platform::file_facts(file)?;
        Ok(Self { len, written })
    }

    /// The one of the file at `path`, which stands in nobody's way for it; `None` when none is there.
    pub fn at(path: &Path) -> io::Result<Option<Self>> {
        match platform::open_to_ask(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            opened => opened.and_then(|own| Self::of(&own)).map(Some),
        }
        .map_err(|error| at_path(error, path))
    }
}

/// A file as somebody read it: which one it is, and what was in it. Another one in its place is not it,
/// however alike, and neither is this one once somebody wrote into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnownFile {
    identity: FileIdentity,
    pub(super) noted: Noted,
}

impl KnownFile {
    pub(super) fn of(file: &File) -> io::Result<Self> {
        let facts = platform::file_facts(file)?;
        let noted = Noted { len: facts.len, written: facts.written };
        Ok(Self { identity: FileIdentity::from(file, &facts), noted })
    }

    /// The file at `path`, which stands in nobody's way for it; `None` when none is there.
    pub(super) fn at(path: &Path) -> io::Result<Option<Self>> {
        let ask = || -> io::Result<Option<Self>> {
            let own = platform::open_to_ask(path)?;
            own.metadata()?.is_file().then(|| Self::of(&own)).transpose()
        };
        match ask() {
            Err(error) if is_gone(&error) => Ok(None),
            known => known.map_err(|error| at_path(error, path)),
        }
    }

    /// The volume it is on.
    pub(super) const fn volume(self) -> u32 {
        self.identity.volume()
    }

    /// Its identity as the catalogue keeps it beside its length and its time.
    pub(super) fn to_bytes(self) -> Vec<u8> {
        let (volume, own) = match self.identity {
            FileIdentity::Number { volume, number } => (volume, vec![number]),
            FileIdentity::Looks { volume, len, created, written } => {
                (volume, vec![len, created, written])
            }
        };
        let own = own.into_iter().flat_map(u64::to_le_bytes);
        volume.to_le_bytes().into_iter().chain(own).collect()
    }

    /// The one whose length and time are `len` and `written` and whose [`Self::to_bytes`] are `bytes`.
    pub(super) fn from_bytes(bytes: &[u8], (len, written): (u64, u64)) -> Option<Self> {
        let (volume, own) = bytes.split_first_chunk()?;
        let volume = u32::from_le_bytes(*volume);
        let (own, []) = own.as_chunks() else { return None };
        let identity = match own {
            [number] => FileIdentity::Number { volume, number: u64::from_le_bytes(*number) },
            [len, created, written] => {
                let [len, created, written] =
                    [len, created, written].map(|own| u64::from_le_bytes(*own));
                FileIdentity::Looks { volume, len, created, written }
            }
            _ => return None,
        };
        Some(Self { identity, noted: Noted { len, written } })
    }
}

/// The files of a clip that have no id of their own, as they were when the clip was read: what a delete of
/// the user takes, and nothing that came into their places since.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipFiles {
    /// `None` for a clip that is only on a copy.
    pub(super) video: Option<KnownFile>,
    /// The input track, also one that was removed for good and is still there.
    pub(super) input: Option<KnownFile>,
}

impl ClipFiles {
    /// The ones of the clip whose video is at `video`, or was.
    pub(super) fn at(video: &Path) -> io::Result<Self> {
        Ok(Self { video: KnownFile::at(video)?, input: KnownFile::at(&input_path(video))? })
    }
}

/// A file that stays what it is while this lives (module doc). It does not open while anybody writes
/// it, or has it open without letting others rename and delete it.
#[derive(Debug)]
pub struct HeldFile {
    path: PathBuf,
    file: File,
}

impl HeldFile {
    /// Holds the file at `path` to be read.
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut read = OpenOptions::new();
        Self::held(path, read.access_mode(GENERIC_READ.0 | DELETE.0))
    }

    /// Holds the file at `path` to be written by this one alone, with what `options` say of flags and
    /// of whether it is there yet; its access and its sharing are this function's.
    pub fn open_to_write(path: &Path, options: &mut OpenOptions) -> io::Result<Self> {
        let access = GENERIC_READ.0 | GENERIC_WRITE.0 | DELETE.0;
        Self::held(path, options.write(true).access_mode(access))
    }

    fn held(path: &Path, options: &mut OpenOptions) -> io::Result<Self> {
        if fs::symlink_metadata(path).is_ok_and(|own| own.is_symlink()) {
            return Err(io::Error::other("it only leads to another file"));
        }
        let file = options.share_mode(FILE_SHARE_READ.0).open(path)?;
        Ok(Self { file, path: path.to_owned() })
    }

    pub const fn file(&self) -> &File {
        &self.file
    }

    /// Where it lies, under the name it has now.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn identity(&self) -> io::Result<FileIdentity> {
        FileIdentity::of(&self.file)
    }

    /// Gives it the name `to` on its own drive. A file that has the name stays, and so does this one:
    /// `AlreadyExists`.
    pub fn rename(&mut self, to: &Path) -> io::Result<()> {
        platform::rename_held(&self.file, to)?;
        to.clone_into(&mut self.path);
        Ok(())
    }

    /// Deletes it for good.
    pub fn delete(self) -> io::Result<()> {
        Self::delete_all(vec![self])
    }

    /// Deletes `files` for good, all of them, or none when one cannot go. A program that dies between
    /// two marks leaves the files behind it: those that were marked go. One that is still there afterwards,
    /// because the drive keeps it for a program that has it open, is an error.
    pub fn delete_all(files: Vec<Self>) -> io::Result<()> {
        let mut going = Vec::with_capacity(files.len());
        for (at, own) in files.iter().enumerate() {
            let marked = own.identity().and_then(|identity| {
                platform::set_doomed(&own.file, true)?;
                Ok((own.path.clone(), identity))
            });
            match marked {
                Ok(own) => going.push(own),
                Err(error) => {
                    for marked in files.iter().take(at) {
                        if let Err(error) = platform::set_doomed(&marked.file, false) {
                            tracing::error!("{} goes though: {error}", marked.path.display());
                        }
                    }
                    return Err(error);
                }
            }
        }
        drop(files);
        let stays = going.iter().any(|(path, was)| match FileIdentity::at(path) {
            // Another clip may have the name already.
            Ok(now) => now == *was,
            Err(error) => error.kind() != io::ErrorKind::NotFound,
        });
        if stays { Err(io::Error::other("the file is still there")) } else { Ok(()) }
    }
}

/// The file at `path`, held; `None` when there is none.
pub(super) fn held(path: &Path) -> io::Result<Option<HeldFile>> {
    match HeldFile::open(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        held => held.map(Some).map_err(|error| at_path(error, path)),
    }
}

/// The file is not there, or its folder is not.
fn is_gone(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
}

/// Why nobody may touch the files under a clip's name (module doc).
#[derive(Debug)]
pub enum NotProven {
    /// No clip has the name, and no video either.
    NotThere,
    /// They are another clip's, or a video's that is just being saved.
    Anothers,
    /// Nobody can tell now. A file that did not open says so as Windows did, with its code.
    CannotTell(io::Error),
}

impl fmt::Display for NotProven {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotThere => f.write_str("the clip is not there"),
            Self::Anothers => f.write_str("the files are another clip's"),
            Self::CannotTell(error) => error.fmt(f),
        }
    }
}

impl error::Error for NotProven {}

/// A clip whose files were proven to be its own, under its lock, as they are now. Nobody writes to
/// the clip, renames it or takes its video or its sidecar away while this lives. Bound to the thread
/// that took it, as the lock is.
#[derive(Debug)]
pub struct HeldClip {
    // The files go before the lock.
    pub(super) video: Option<HeldFile>,
    pub(super) sidecar: HeldFile,
    pub(super) entry: ClipEntry,
    pub(super) lock: ClipLock,
}

impl HeldClip {
    /// The clip `clip`, whose video is, or was, at `video`; waits for another writer of the clip as
    /// every write does (`super::lock`). What a program that died left of the clip is ended first: its
    /// files are not all in their places before, and work on them would mix with it.
    pub fn of(clip: ClipId, video: &Path) -> Result<Self, NotProven> {
        let lock = ClipLock::take(clip).map_err(NotProven::CannotTell)?;
        end_of(clip, video).map_err(NotProven::CannotTell)?;
        let (sidecar, own) = own_sidecar(clip, video, HeldFile::open, HeldFile::file)?;
        let held = match HeldFile::open(video) {
            Ok(held) => Some(held),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(NotProven::CannotTell(error)),
        };
        let (size, modified) = match (&held, own.standing_copy()) {
            (Some(held), _) => of_video(&held.file.metadata().map_err(NotProven::CannotTell)?),
            (None, Some(copy)) => (copy.size, copy.file_modified),
            (None, None) => (ByteSize::ZERO, WallTime::default()),
        };
        let files = ClipFiles::at(video).map_err(NotProven::CannotTell)?;
        let paths = (video.to_owned(), sidecar.path().to_owned());
        let entry = scan::listed(own, paths, (size, modified, files));
        Ok(Self { video: held, sidecar, entry, lock })
    }

    /// The clip as its files are now. One whose video is nowhere, neither here nor on a copy, has no
    /// size.
    pub const fn entry(&self) -> &ClipEntry {
        &self.entry
    }

    /// Its video; `None` when it is not on this PC.
    pub const fn video(&self) -> Option<&HeldFile> {
        self.video.as_ref()
    }
}

impl From<NotProven> for io::Error {
    fn from(why: NotProven) -> Self {
        match why {
            NotProven::NotThere => io::ErrorKind::NotFound.into(),
            NotProven::Anothers => Self::new(io::ErrorKind::InvalidData, why),
            NotProven::CannotTell(error) => error,
        }
    }
}

/// What `open` makes of the sidecar beside `video`, and where that is. A folder that tells the case of names
/// apart has it under one spelling of its ending only, and another program may have chosen that. One that is
/// not there would be the usual one.
pub(super) fn sidecar_by<T>(
    video: &Path,
    open: impl Fn(&Path) -> io::Result<T>,
) -> (PathBuf, io::Result<T>) {
    let usual = video.with_extension("json");
    let opened = open(&usual);
    if !opened.as_ref().is_err_and(is_gone) {
        return (usual, opened);
    }
    // Each bit is a letter in capitals.
    let others = (1..1 << "json".len()).map(|capitals: u32| {
        let own = (0..)
            .zip("json".chars())
            .map(|(at, own)| if capitals >> at & 1 == 1 { own.to_ascii_uppercase() } else { own });
        let path = video.with_extension(own.collect::<String>());
        let opened = open(&path);
        (path, opened)
    });
    let mut others = others.filter(|(_, opened)| !opened.as_ref().is_err_and(is_gone));
    others.next().unwrap_or((usual, opened))
}

/// Where the sidecar beside `video` is, or would be.
pub(super) fn sidecar_of(video: &Path) -> PathBuf {
    sidecar_by(video, |path| fs::symlink_metadata(path)).0
}

/// The sidecar of the clip `clip`, whose video is, or was, at `video`, for a caller that has the
/// clip's lock and changes no file of it by this alone.
pub(super) fn read_own(clip: ClipId, video: &Path) -> Result<Sidecar, NotProven> {
    own_sidecar(clip, video, |path| File::open(path), |own| own).map(|(_file, own)| own)
}

/// Whose the sidecar beside `video` is; `None` when there is none.
pub(super) fn owner(video: &Path) -> io::Result<Option<ClipId>> {
    match sidecar_by(video, id_in).1 {
        Err(error) if is_gone(&error) => Ok(None),
        own => own.map(Some),
    }
}

/// The id in the sidecar at `path`.
fn id_in(path: &Path) -> io::Result<ClipId> {
    #[derive(Deserialize)]
    struct Own {
        id: ClipId,
    }
    let read = fs::read(path).and_then(|bytes| Ok(serde_json::from_slice::<Own>(&bytes)?.id));
    read.map_err(|error| at_path(error, path))
}

/// The one place that says whose the files under a name are: `open` opens the sidecar beside
/// `video`, which `file` reads.
fn own_sidecar<T>(
    clip: ClipId,
    video: &Path,
    open: impl Fn(&Path) -> io::Result<T>,
    file: impl Fn(&T) -> &File,
) -> Result<(T, Sidecar), NotProven> {
    let (path, opened) = sidecar_by(video, open);
    let opened = match opened {
        Ok(opened) => opened,
        Err(error) if is_gone(&error) => {
            return Err(match FileIdentity::at(video) {
                Err(error) if is_gone(&error) => NotProven::NotThere,
                _ => NotProven::Anothers,
            });
        }
        Err(error) => return Err(NotProven::CannotTell(error)),
    };
    let mut bytes = Vec::new();
    file(&opened).read_to_end(&mut bytes).map_err(NotProven::CannotTell)?;
    let own = parsed(&bytes, &path).map_err(NotProven::CannotTell)?;
    if own.id == clip { Ok((opened, own)) } else { Err(NotProven::Anothers) }
}

/// Does `work` while no writer of this program renames the clip `clip`, cuts it or gives its name to another
/// one; its video is, or was, at `video`. `work` gets the bytes of the sidecar, what they say, and the length
/// and the time of the video, if it is here.
pub fn while_it_stays<T>(
    clip: ClipId,
    video: &Path,
    work: impl FnOnce((&[u8], &Sidecar), Option<(ByteSize, WallTime)>) -> T,
) -> Result<T, NotProven> {
    let _lock = ClipLock::take(clip).map_err(NotProven::CannotTell)?;
    let (path, read) = sidecar_by(video, |path| fs::read(path));
    let bytes = if_there(read)?.ok_or(NotProven::NotThere)?;
    let own = parsed(&bytes, &path).map_err(NotProven::CannotTell)?;
    if own.id != clip {
        return Err(NotProven::Anothers);
    }
    let placed = if_there(fs::metadata(video))?.map(|video| of_video(&video));
    Ok(work((&bytes, &own), placed))
}

fn if_there<T>(read: io::Result<T>) -> Result<Option<T>, NotProven> {
    match read {
        Ok(own) => Ok(Some(own)),
        Err(error) if is_gone(&error) => Ok(None),
        Err(error) => Err(NotProven::CannotTell(error)),
    }
}

fn parsed(bytes: &[u8], path: &Path) -> io::Result<Sidecar> {
    let own = serde_json::from_slice(bytes);
    own.map_err(|e| at_path(io::Error::new(io::ErrorKind::InvalidData, e), path))
}

#[cfg(test)]
#[path = "proven/held_tests.rs"]
mod tests;
