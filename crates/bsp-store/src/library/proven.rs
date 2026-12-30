//! What is deleted, moved or put in a place is the very file that was meant. Losing a clip is the
//! worst Backspin can do, and a path proves nothing: the user renames a clip and gives its old name
//! to another one, and a worker comes back to it a minute later.
//!
//! - **A file that was proven** stays what it is while it is held ([`HeldFile`]): others read it,
//!   nobody writes it, replaces it or takes its name. What is found out of it, a sum or an id, is
//!   true until it is let go, and it gets another name or goes through the same hold.
//! - **Whose the files under a name are** ([`HeldClip`]) is decided under the clip's lock from what
//!   the disk says now: the id in the sidecar. There are three answers, yes, no and "cannot tell"
//!   ([`NotProven`]), and only a yes lets anybody touch a file. A sidecar that somebody has open, or
//!   that a later Backspin wrote in a way this one does not read, is no "no".
//! - **Who only reads** ([`while_it_stays`]) holds the lock and no file: a player that has the video open in
//!   its own way is in nobody's way then.
//! - **A file without an id of its own** (a video, a picture, an input track) is told by what it is
//!   ([`FileIdentity`]), noted while it was the clip's: for what has to be ended after a program
//!   died between two files.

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
use super::lock::ClipLock;
use super::scan::of_video;
use crate::{at_path, platform};

/// Which file one is, whatever it is called: two of these are equal only when they are of one file.
/// It can be written down and compared after a program died.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileIdentity {
    /// Its volume and its number there, which it keeps for its life.
    Number { volume: u32, number: u64 },
    /// Where the file system gives no lasting numbers (FAT, exFAT): what a rename leaves as it is.
    Looks { volume: u32, len: u64, created: u64, written: u64 },
}

impl FileIdentity {
    pub fn of(file: &File) -> io::Result<Self> {
        let platform::FileFacts { volume, number, len, created, written } =
            platform::file_facts(file)?;
        Ok(match number {
            Some(number) => Self::Number { volume, number },
            None => Self::Looks { volume, len, created, written },
        })
    }

    /// The one of the file at `path`, which stands in nobody's way for it.
    pub fn at(path: &Path) -> io::Result<Self> {
        Self::of(&platform::open_to_ask(path)?)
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

    /// Deletes `files` for good, all of them or none: they go together when the last mark is set,
    /// also when this program dies then. One that is still there afterwards, because the drive keeps it
    /// for a program that has it open, is an error.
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

/// Why nobody may touch the files under a clip's name (module doc).
#[derive(Debug)]
pub enum NotProven {
    /// No clip has the name, and no video either.
    NotThere,
    /// They are another clip's, or a video's that is just being saved.
    Anothers,
    /// Nobody can tell now.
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
    /// every write does (`super::lock`).
    pub fn of(clip: ClipId, video: &Path) -> Result<Self, NotProven> {
        let lock = ClipLock::take(clip).map_err(NotProven::CannotTell)?;
        let sidecar_path = video.with_extension("json");
        let sidecar = match HeldFile::open(&sidecar_path) {
            Ok(sidecar) => sidecar,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(match FileIdentity::at(video) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => NotProven::NotThere,
                    _ => NotProven::Anothers,
                });
            }
            Err(error) => return Err(NotProven::CannotTell(error)),
        };
        let own = read(&sidecar).map_err(NotProven::CannotTell)?;
        if own.id != clip {
            return Err(NotProven::Anothers);
        }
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
        let video_path = video.to_owned();
        let entry = ClipEntry { id: clip, sidecar: own, video_path, sidecar_path, size, modified };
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

/// Does `work` while no writer of this program renames the clip `clip`, cuts it or gives its name to another
/// one; its video is, or was, at `video`. `work` gets the bytes of the sidecar, what they say, and the length
/// and the time of the video, if it is here.
pub fn while_it_stays<T>(
    clip: ClipId,
    video: &Path,
    work: impl FnOnce((&[u8], &Sidecar), Option<(ByteSize, WallTime)>) -> T,
) -> Result<T, NotProven> {
    let _lock = ClipLock::take(clip).map_err(NotProven::CannotTell)?;
    let path = video.with_extension("json");
    let bytes = if_there(fs::read(&path))?.ok_or(NotProven::NotThere)?;
    let own: Sidecar = parsed(&bytes, &path).map_err(NotProven::CannotTell)?;
    if own.id != clip {
        return Err(NotProven::Anothers);
    }
    let placed = if_there(fs::metadata(video))?.map(|video| of_video(&video));
    Ok(work((&bytes, &own), placed))
}

fn if_there<T>(read: io::Result<T>) -> Result<Option<T>, NotProven> {
    match read {
        Ok(own) => Ok(Some(own)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(NotProven::CannotTell(error)),
    }
}

fn read(sidecar: &HeldFile) -> io::Result<Sidecar> {
    let mut bytes = Vec::new();
    (&sidecar.file).read_to_end(&mut bytes).map_err(|error| at_path(error, &sidecar.path))?;
    parsed(&bytes, &sidecar.path)
}

fn parsed(bytes: &[u8], path: &Path) -> io::Result<Sidecar> {
    let own = serde_json::from_slice(bytes);
    own.map_err(|e| at_path(io::Error::new(io::ErrorKind::InvalidData, e), path))
}

#[cfg(test)]
#[path = "proven_tests.rs"]
mod tests;
