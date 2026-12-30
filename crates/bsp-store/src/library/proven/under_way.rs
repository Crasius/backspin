//! Work on more than one file of a clip, written down beside them. Windows renames one file at a time,
//! and a program that dies between two of them leaves a video under one name and its sidecar under
//! another: nobody finds the clip. So before the first file moves, a small hidden file in the clip's
//! folder says what is under way ([`UnderWay`]), and it goes when all of it stands. It is on the disk
//! the clips are on, so a drive that is out for a while brings its notes along, and no database
//! has to open for them.
//!
//! **Whoever looks at the folder ends what is left** ([`end_all`]). The clip's lock says whether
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

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bsp_model::ids::ClipId;
use serde::{Deserialize, Serialize};

use super::{FileIdentity, HeldFile, NotProven, read_own};
use crate::library::input::{self, input_path};
use crate::library::lock::ClipLock;
use crate::library::ops::file_name;
use crate::library::picture;
use crate::{at_path, atomic};

/// The extension of a note, `.<clip>.<process>-<number>.unfinished`.
const ENDING: &str = "unfinished";

/// A note.
#[derive(Debug, Serialize, Deserialize)]
struct Note {
    clip: ClipId,
    work: Work,
}

/// Names are stems and file names in the note's own folder.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Work {
    /// The clip's files go from the stem `was` to `becomes`: the sidecar, and `files` by their
    /// extension.
    Rename { was: String, becomes: String, files: Vec<(String, FileIdentity)> },
    /// The file `part` becomes the input track of the clip at the stem `of`, which has this `video`.
    Track { of: String, video: FileIdentity, part: String, track: FileIdentity },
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
        Self::note(was, &Note { clip, work })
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
        Self::note(video, &Note { clip, work })
    }

    fn note(video: &Path, own: &Note) -> io::Result<Self> {
        let name = video.with_file_name(own.clip.to_string());
        let note = atomic::temp_path(&name)?.with_extension(ENDING);
        atomic::write_new_json(&note, own)?;
        Ok(Self { note })
    }

    /// All of it stands, or all of it is as it was.
    pub fn over(self) {
        if let Err(error) = fs::remove_file(&self.note) {
            tracing::warn!("The note of work that is over stays: {error}");
        }
    }
}

/// Whether a file called `name` is a note.
pub(in crate::library) fn is_note(name: &str) -> bool {
    let of_whom =
        name.strip_prefix('.').and_then(|own| own.strip_suffix(ENDING)?.strip_suffix('.'));
    of_whom.and_then(|own| own.split_once('.')).is_some_and(|(clip, written)| {
        clip.parse::<ClipId>().is_ok_and(|own| own.to_string() == clip)
            && input::is_a_writers(written)
    })
}

/// Ends what dead programs left in one folder (module doc): its `notes`, and its `parts` of input
/// tracks. Whether any file is another than before.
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
    let read = || -> io::Result<Note> { Ok(serde_json::from_slice(&fs::read(path)?)?) };
    let Ok(_lock) = ClipLock::take_within(read()?.clip, Some(Duration::ZERO)) else {
        return Ok(false);
    };
    // Its program may have ended it just before the lock was free.
    let Note { clip, work } = match read() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
        read => read?,
    };
    match &work {
        Work::Rename { was, becomes, files } => end_rename(path, clip, [was, becomes], files)?,
        Work::Track { of, video, part, track } => {
            let part = (path.with_file_name(part), *track);
            end_track(clip, (&path.with_file_name(format!("{of}.mp4")), *video), part)?;
        }
    }
    fs::remove_file(path)?;
    tracing::info!("Ended what a program that died began with clip {clip}.");
    Ok(true)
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
                let mut held = HeldFile::open(&from).map_err(|error| at_path(error, &from))?;
                if held.identity()? != *own {
                    return Err(at_path(io::Error::other("it is another file now"), &from));
                }
                held.rename(&to).map_err(|error| at_path(error, &to))?;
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
    let mut held = match HeldFile::open(&part) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        held => held.map_err(|error| at_path(error, &part))?,
    };
    if held.identity()? != track {
        return Err(at_path(io::Error::other("it is another file now"), &part));
    }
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
