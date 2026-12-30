//! Work on more than one file of a clip, written down beside them. Windows renames one file at a time,
//! and a program that dies between two of them leaves a video under one name and its sidecar under
//! another: nobody finds the clip. So before the first file moves, a small hidden file in the clip's
//! folder says what is under way ([`UnderWay`]), and it goes when all of it stands. It is on the disk
//! the clips are on, so a drive that is out for a while brings its notes along, and no database
//! has to open for them. A clip has one at most: it has the clip's id for its name.
//!
//! **Whoever looks at the folder ends what is left** ([`end_all`]), and whoever is about to touch the
//! clip's files does so first ([`end_of`]). The clip's lock says whether
//! its program still works, because it is held throughout and falls free when its holder dies. A file
//! is moved only when it is the one that was noted ([`FileIdentity`]), through its hold and to a name
//! that is free. A clip that was saved under one of the names since keeps all of its files. What
//! cannot be told now, because somebody has a file open or a drive says other numbers than before,
//! stays as it is with its note, and the next look tries again.
//!
//! - **A rename** ([`UnderWay::rename`]) is ended where the sidecar is: under the old name every file
//!   goes back to it, under the new one the others follow. The sidecar moves last, so the way back
//!   is the usual one.
//! - **The input track of a new clip** ([`UnderWay::track`]): the clip was published with it, so it gets
//!   it, unless the clip or its video is another one by now or the user removed the track. Then the
//!   part goes, and so does every part nobody noted: its clip was never made.
//! - **Another video in the place of a clip's own** ([`UnderWay::replace`], [`swap`]): the sidecar says
//!   whether the clip is the new one already. Then the old video goes, else it comes back.

mod swap;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bsp_model::ids::ClipId;
use serde::{Deserialize, Serialize};

use super::{FileIdentity, HeldFile, NotProven, held_as, read_own};
use crate::library::input::input_path;
use crate::library::lock::ClipLock;
use crate::library::ops::file_name;
use crate::library::picture;
use crate::{at_path, atomic};

pub(in crate::library) use swap::{Change, Swapped};

/// What a note's name ends in: `.<clip>.unfinished`.
const ENDING: &str = ".unfinished";

/// A note. Names are stems and file names in its own folder.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Work {
    /// The clip's files go from the stem `was` to `becomes`: the sidecar, and `files` by their
    /// extension.
    Rename { was: String, becomes: String, files: Vec<(String, FileIdentity)> },
    /// The file `part` becomes the input track of the clip at the stem `of`, which has this `video`.
    Track { of: String, video: FileIdentity, part: String, track: FileIdentity },
    /// Other files take the places of the clip's own.
    Replace(swap::Swap),
}

/// Work this program has under way (module doc). It stays written down unless it is [`Self::over`].
#[derive(Debug)]
pub(in crate::library) struct UnderWay {
    note: PathBuf,
}

impl UnderWay {
    /// The clip `clip` goes from the name of the video `was` to that of `becomes`, with its sidecar and
    /// these `files`. The caller holds its lock and has moved nothing yet.
    pub fn rename(
        clip: ClipId,
        (was, becomes): (&Path, &Path),
        files: &[HeldFile],
    ) -> io::Result<Self> {
        let known = |own: &HeldFile| {
            let kind = own.path().extension().unwrap_or_default().to_string_lossy().into_owned();
            Ok((kind, own.identity()?))
        };
        let files = files.iter().map(known).collect::<io::Result<_>>()?;
        let work = Work::Rename { was: stem_of(was)?, becomes: stem_of(becomes)?, files };
        Self::note(clip, was, &work)
    }

    /// The new clip `clip` at `video` gets `part` as its input track. The caller holds its lock and has
    /// not written its sidecar yet.
    pub fn track(clip: ClipId, video: &Path, part: &HeldFile) -> io::Result<Self> {
        let work = Work::Track {
            of: stem_of(video)?,
            video: FileIdentity::at(video)?,
            part: name_of(part.path())?,
            track: part.identity()?,
        };
        Self::note(clip, video, &work)
    }

    /// Another video takes the place of the clip's own at `video`, and another input track that of its
    /// track, where that does not stay. The sidecar gets `change` once both have their places. The
    /// caller holds the clip's lock and has moved nothing yet.
    pub fn replace(
        clip: ClipId,
        video: &Path,
        files: (Swapped, Option<Swapped>),
        change: Change,
    ) -> io::Result<Self> {
        Self::note(clip, video, &Work::Replace(swap::Swap::new(video, files, change)?))
    }

    fn note(clip: ClipId, video: &Path, work: &Work) -> io::Result<Self> {
        let note = note_of(clip, video);
        atomic::write_new_json(&note, work)?;
        Ok(Self { note })
    }

    /// All of it stands, or all of it is as it was.
    pub fn over(self) {
        if let Err(error) = fs::remove_file(&self.note) {
            tracing::warn!("The note of work that is over stays: {error}");
        }
    }
}

/// The note of the clip `clip`, whose video is at `video`.
fn note_of(clip: ClipId, video: &Path) -> PathBuf {
    video.with_file_name(format!(".{clip}{ENDING}"))
}

/// Whether a file called `name` is a note.
pub(in crate::library) fn is_note(name: &str) -> bool {
    clip_of(name).is_some()
}

/// The clip of the note called `name`.
fn clip_of(name: &str) -> Option<ClipId> {
    let clip = name.strip_prefix('.')?.strip_suffix(ENDING)?;
    clip.parse::<ClipId>().ok().filter(|own| own.to_string() == clip)
}

/// Ends what dead programs left in one folder (module doc): its `notes`, and its `parts`, the files
/// that never became a clip's. Whether any file is another than before.
pub(in crate::library) fn end_all(notes: &[PathBuf], parts: &[PathBuf]) -> bool {
    let mut has_changed = false;
    // A part goes once no note names it, so nobody deletes one whose note cannot be ended.
    let mut is_told = true;
    for note in notes {
        match end(note) {
            Ok(ended) => (has_changed, is_told) = (has_changed || ended, is_told && ended),
            Err(error) => {
                is_told = false;
                tracing::warn!("{} is left for the next look: {error}", file_name(note));
            }
        }
    }
    if is_told {
        for part in parts {
            // Whoever still writes one has it open.
            has_changed |= HeldFile::open(part).and_then(HeldFile::delete).is_ok();
        }
    }
    has_changed
}

/// Ends the work of the note at `path`; `false` while its program is at it.
fn end(path: &Path) -> io::Result<bool> {
    let clip = clip_of(&name_of(path)?).ok_or(io::ErrorKind::InvalidFilename)?;
    let Ok(_lock) = ClipLock::take_within(clip, Some(Duration::ZERO)) else {
        return Ok(false);
    };
    end_held(clip, path)?;
    Ok(true)
}

/// Ends what a program that died left of the clip `clip`, whose video is, or was, at `video`, for a
/// caller that has the clip's lock. An error when that cannot be done now.
pub(in crate::library) fn end_of(clip: ClipId, video: &Path) -> io::Result<()> {
    end_held(clip, &note_of(clip, video))
}

/// [`end`] under the clip's lock.
fn end_held(clip: ClipId, path: &Path) -> io::Result<()> {
    let work: Work = match fs::read(path) {
        // Its program may have ended it just before the lock was free.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        read => serde_json::from_slice(&read?)?,
    };
    match &work {
        Work::Rename { was, becomes, files } => end_rename(path, clip, [was, becomes], files)?,
        Work::Track { of, video, part, track } => {
            let part = (path.with_file_name(part), *track);
            end_track(clip, (&path.with_file_name(format!("{of}.mp4")), *video), part)?;
        }
        Work::Replace(own) => own.end(clip, path.parent().unwrap_or(path))?,
    }
    fs::remove_file(path)?;
    tracing::info!("Ended what a program that died began with clip {clip}.");
    Ok(())
}

/// Brings the files of `clip` under the name its sidecar has; an error when that cannot be told or
/// done now.
fn end_rename(
    note: &Path,
    clip: ClipId,
    names: [&str; 2],
    files: &[(String, FileIdentity)],
) -> io::Result<()> {
    let [was, becomes] = names.map(|stem| note.with_file_name(format!("{stem}.mp4")));
    let has_it = |video: &Path| match read_own(clip, video) {
        Ok(_) => Ok(true),
        Err(NotProven::CannotTell(error)) => Err(error),
        Err(_) => Ok(false),
    };
    let (from, to) = match (has_it(&was)?, has_it(&becomes)?) {
        (true, false) => (&becomes, &was),
        (false, true) => (&was, &becomes),
        (false, false) => {
            // It was deleted or taken elsewhere since. A file of it that is left has no clip.
            let is_here = |(kind, own): &(String, FileIdentity)| {
                [&was, &becomes].iter().any(|video| {
                    FileIdentity::at(&video.with_extension(kind)).is_ok_and(|now| now == *own)
                })
            };
            return if files.iter().any(is_here) {
                Err(io::Error::other("its sidecar is under neither name"))
            } else {
                Ok(())
            };
        }
        (true, true) => return Err(io::Error::other("its sidecar is under both names")),
    };
    for (kind, own) in files {
        let (from, to) = (from.with_extension(kind), to.with_extension(kind));
        match FileIdentity::at(&from) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(at_path(error, &from)),
            Ok(now) if now == *own => {
                if let Some(mut held) = held_as(&from, *own)? {
                    held.rename(&to).map_err(|error| at_path(error, &to))?;
                }
            }
            // Another clip's, as long as this one has its own. A picture is made again.
            Ok(_) if kind == picture::EXTENSION || to.exists() => {}
            Ok(_) => {
                return Err(at_path(io::Error::other("nobody can tell whose it is"), &from));
            }
        }
    }
    Ok(())
}

/// Gives `clip`, when it is the one at `video`, the part of a track it was published with; else the
/// part goes.
fn end_track(
    clip: ClipId,
    (video, was): (&Path, FileIdentity),
    (part, track): (PathBuf, FileIdentity),
) -> io::Result<()> {
    let Some(mut held) = held_as(&part, track)? else { return Ok(()) };
    let is_its = match read_own(clip, video) {
        Ok(sidecar) => {
            let now = FileIdentity::at(video);
            !sidecar.input_removed && now.map_err(|error| at_path(error, video))? == was
        }
        Err(NotProven::CannotTell(error)) => return Err(error),
        Err(_) => false,
    };
    let track = input_path(video);
    if is_its && !track.exists() {
        held.rename(&track).map_err(|error| at_path(error, &track))
    } else {
        held.delete()
    }
}

fn stem_of(video: &Path) -> io::Result<String> {
    text(video.file_stem())
}

fn name_of(path: &Path) -> io::Result<String> {
    text(path.file_name())
}

fn text(name: Option<&std::ffi::OsStr>) -> io::Result<String> {
    let name = name.and_then(std::ffi::OsStr::to_str).map(str::to_owned);
    name.ok_or_else(|| io::ErrorKind::InvalidFilename.into())
}

#[cfg(test)]
#[path = "under_way_tests.rs"]
mod tests;
