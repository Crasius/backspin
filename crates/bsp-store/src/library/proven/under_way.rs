//! Work on more than one file of a clip, written down beside them. Windows renames one file at a time,
//! and a program that dies between two of them leaves a video under one name and its sidecar under
//! another: nobody finds the clip. So before the first file moves, a small hidden file in the clip's
//! folder says what is under way ([`UnderWay`]), and it goes when all of it stands. It is on the disk
//! the clips are on, so a drive that is out for a while brings its notes along, and no database
//! has to open for them. A clip has one at most: it has the clip's id for its name.
//!
//! **Whoever looks at the folder ends what is left** ([`end_all`]), and whoever is about to touch the
//! clip's files does so first ([`end_of`]). The note itself says whether its program still works: that
//! one has it open and lets nobody else take it, on a share no other PC either, and Windows lets go of
//! it when the program dies. A file is moved only when it is the one that was noted ([`Noted`]), through
//! its hold and to a name that is free. A clip that was saved under one of the names since keeps all of
//! its files. What cannot be told or done now, because somebody has a file open, stays as it is with
//! its note. The look says so ([`ScanNote`]), and the next one tries again.
//!
//! - **A rename** ([`UnderWay::rename`]) is ended where the sidecar is: under the old name every file
//!   goes back to it, under the new one the others follow. The sidecar moves last, so the way back
//!   is the usual one.
//! - **The input track of a new clip** ([`UnderWay::track`]): the clip was published with it, so it gets
//!   it, unless another clip has the name by now or the user removed the track. Then the part goes.
//! - **Another video in the place of a clip's own** ([`UnderWay::replace`], [`swap`]): the sidecar says
//!   whether the clip is the new one already. Then the old video goes, else it comes back.
//!
//! **A file that never became a clip's** goes when nobody has it open and no note is in its folder
//! ([`end_part`]).
//!
//! **What 0.8.0 left** is ended as it would have ended it. It wrote its renames into its catalogue
//! ([`end_rename_of`]) and nothing of a track.

mod swap;

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bsp_model::ids::ClipId;
use serde::{Deserialize, Serialize};

use super::{HeldFile, NotProven, Noted, held, owner, read_own};
use crate::library::input::{self, input_path};
use crate::library::lock::ClipLock;
use crate::library::ops::file_name;
use crate::library::{ScanNote, ScanProblem, picture};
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
    Rename { was: String, becomes: String, files: Vec<(String, Noted)> },
    /// The file `part` becomes the input track of the clip at the stem `of`.
    Track { of: String, part: String },
    /// Other files take the places of the clip's own.
    Replace(swap::Swap),
}

/// Work this program has under way (module doc). It stays written down unless it is [`Self::over`].
#[derive(Debug)]
pub(in crate::library) struct UnderWay {
    note: HeldFile,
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
            Ok((kind, Noted::of(own.file())?))
        };
        let files = files.iter().map(known).collect::<io::Result<_>>()?;
        let work = Work::Rename { was: stem_of(was)?, becomes: stem_of(becomes)?, files };
        Self::note(clip, was, &work)
    }

    /// The new clip `clip` at `video` gets the file `part` beside it as its input track. The caller holds
    /// its lock and the part, and has not written its sidecar yet.
    pub fn track(clip: ClipId, video: &Path, part: &Path) -> io::Result<Self> {
        Self::note(clip, video, &Work::Track { of: stem_of(video)?, part: name_of(part)? })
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

    /// Writes `work` down, whole before it has its name, and keeps it open.
    fn note(clip: ClipId, video: &Path, work: &Work) -> io::Result<Self> {
        let path = note_of(clip, video);
        let words = serde_json::to_vec_pretty(work)?;
        let hidden = atomic::temp_path(&path)?;
        let new = HeldFile::open_to_write(&hidden, File::options().create_new(true));
        let mut note = new.map_err(|error| at_path(error, &hidden))?;
        if let Err(error) = atomic::fill(note.file(), &words).and_then(|()| note.rename(&path)) {
            if let Err(left) = note.delete() {
                tracing::warn!("{} stays: {left}", hidden.display());
            }
            return Err(at_path(error, &path));
        }
        Ok(Self { note })
    }

    /// All of it stands, or all of it is as it was.
    pub fn over(self) {
        if let Err(error) = self.note.delete() {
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
/// that never became a clip's. Whether any file is another than before; what is still written down is in
/// `left`.
pub(in crate::library) fn end_all(
    notes: &[PathBuf],
    parts: &[PathBuf],
    left: &mut Vec<ScanNote>,
) -> bool {
    let mut has_changed = false;
    for note in notes {
        match end(note) {
            Ok(ended) => has_changed |= ended,
            Err(error) => {
                tracing::warn!("{} is left for the next look: {error}", file_name(note));
                let problem = ScanProblem::Unreadable(error.to_string());
                left.push(ScanNote { path: note.clone(), problem });
            }
        }
    }
    for part in parts {
        match end_part(part) {
            Ok(ended) => has_changed |= ended,
            Err(error) => {
                tracing::warn!("{} is left for the next look: {error}", file_name(part));
            }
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
/// caller that has the clip's lock. An error when that cannot be done now, or when a program on another
/// PC is at it.
pub(in crate::library) fn end_of(clip: ClipId, video: &Path) -> io::Result<()> {
    end_held(clip, &note_of(clip, video))
}

/// [`end`] under the clip's lock.
fn end_held(clip: ClipId, path: &Path) -> io::Result<()> {
    // Its program may have ended it just before the lock was free.
    let Some(note) = held(path)? else { return Ok(()) };
    match serde_json::from_reader(io::BufReader::new(note.file())) {
        Ok(Work::Rename { was, becomes, files }) => {
            end_rename(clip, &[was, becomes].map(|own| video_at(path, &own)), &files)?;
        }
        Ok(Work::Track { of, part }) => {
            end_track(clip, &video_at(path, &of), &path.with_file_name(part))?;
        }
        Ok(Work::Replace(own)) => own.end(clip, path.parent().unwrap_or(path))?,
        // In words of a later Backspin.
        Err(error) if error.is_data() => return Err(error.into()),
        // A copy of the folder that was broken off, or a drive that fails. It says nothing.
        Err(error) => tracing::warn!("The note of work on clip {clip} is not whole: {error}"),
    }
    note.delete()?;
    tracing::info!("Ended what a program that died began with clip {clip}.");
    Ok(())
}

/// The video of the stem `stem` in the folder of the note at `path`.
fn video_at(path: &Path, stem: &str) -> PathBuf {
    path.with_file_name(format!("{stem}.mp4"))
}

/// From which of two `names` the files of `clip` go to which, by the one its sidecar has; `None` when it
/// has neither. An error when that cannot be told now.
fn way(
    clip: ClipId,
    [was, becomes]: &[PathBuf; 2],
    video: Option<Noted>,
) -> io::Result<Option<[&Path; 2]>> {
    let has_it = |video: &Path| match read_own(clip, video) {
        Ok(_) => Ok(true),
        Err(NotProven::CannotTell(error)) => Err(error),
        Err(_) => Ok(false),
    };
    let (was, becomes) = (was.as_path(), becomes.as_path());
    Ok(match (has_it(was)?, has_it(becomes)?) {
        (true, false) => Some([becomes, was]),
        (false, true) => Some([was, becomes]),
        (false, false) => None,
        // Somebody copied it. The clip is where its video is.
        (true, true) if video.is_some() && Noted::at(becomes)? == video => Some([was, becomes]),
        (true, true) if video.is_some() && Noted::at(was)? == video => Some([becomes, was]),
        (true, true) => return Err(io::Error::other("its sidecar is under both names")),
    })
}

/// Brings the `files` of `clip` under the one of its two `names` that its sidecar has; an error when that
/// cannot be told or done now.
fn end_rename(clip: ClipId, names: &[PathBuf; 2], files: &[(String, Noted)]) -> io::Result<()> {
    let video = files.iter().find(|(kind, _)| kind == "mp4").map(|(_, own)| *own);
    let Some([from, to]) = way(clip, names, video)? else {
        // It was deleted or taken elsewhere since. A file of it that is left has no clip.
        for (kind, own) in files {
            for name in names {
                if Noted::at(&name.with_extension(kind))? == Some(*own) {
                    return Err(io::Error::other("its sidecar is under neither name"));
                }
            }
        }
        return Ok(());
    };
    for (kind, own) in files {
        let (from, to) = (from.with_extension(kind), to.with_extension(kind));
        match Noted::at(&from)? {
            None => {}
            Some(now) if now == *own => follow(&from, &to)?,
            // Another clip's, as long as this one has its own. A picture is made again.
            Some(_) if kind == picture::EXTENSION || to.exists() => {}
            Some(_) => {
                return Err(at_path(io::Error::other("nobody can tell whose it is"), &from));
            }
        }
    }
    Ok(())
}

/// The file at `from`, when there is one, gets the free name `to`.
fn follow(from: &Path, to: &Path) -> io::Result<()> {
    let Some(mut held) = held(from)? else { return Ok(()) };
    held.rename(to).map_err(|error| at_path(error, to))
}

/// Ends the rename of `clip` from the video `was` to `becomes` that a program of 0.8.0 wrote down;
/// `false` as long as nobody can: its folder is away, or a program has the clip.
pub(in crate::library) fn end_rename_of(
    clip: ClipId,
    was: &Path,
    becomes: &Path,
) -> io::Result<bool> {
    let is_here = was.parent().is_some_and(Path::is_dir);
    let Some(_lock) =
        is_here.then(|| ClipLock::take_within(clip, Some(Duration::ZERO)).ok()).flatten()
    else {
        return Ok(false);
    };
    let names = [was, becomes].map(Path::to_owned);
    let Some([from, to]) = way(clip, &names, None)? else {
        return Ok(true);
    };
    // Else another clip has the name by now, and the files are its.
    if !from.with_extension("json").exists() {
        for kind in ["mp4", input::EXTENSION, picture::EXTENSION] {
            let (from, to) = (from.with_extension(kind), to.with_extension(kind));
            if !to.exists() {
                follow(&from, &to)?;
            }
        }
    }
    Ok(true)
}

/// Gives `clip`, when it is the one at `video`, the file `part` as the track it was published with; else
/// the part goes.
fn end_track(clip: ClipId, video: &Path, part: &Path) -> io::Result<()> {
    let Some(part) = held(part)? else { return Ok(()) };
    match read_own(clip, video) {
        Ok(own) => give_or_drop(part, video, !own.input_removed),
        Err(NotProven::CannotTell(error)) => Err(error),
        Err(_) => part.delete(),
    }
}

/// The input track `part` becomes the one of the clip at `video` when it `is_its` and that has none, or
/// it goes.
fn give_or_drop(mut part: HeldFile, video: &Path, is_its: bool) -> io::Result<()> {
    let track = input_path(video);
    if is_its && !track.exists() {
        part.rename(&track).map_err(|error| at_path(error, &track))
    } else {
        part.delete()
    }
}

/// Ends the file at `path` that never became a clip's; `false` when somebody is at it, or has not ended
/// a note in its folder.
fn end_part(path: &Path) -> io::Result<bool> {
    // Whoever still writes one has it open.
    let Ok(part) = HeldFile::open(path) else { return Ok(false) };
    // Its program wrote its note while it had it open. So one that names it is here by now, also when
    // it was not yet when the folder was listed.
    for item in fs::read_dir(path.parent().unwrap_or(path))? {
        if item?.file_name().to_str().is_some_and(is_note) {
            return Ok(false);
        }
    }
    let of = input::part_of(&name_of(path)?).map(|stem| video_at(path, stem));
    match of {
        Some(video) => end_unnoted(part, &video),
        None => part.delete().map(|()| true),
    }
}

/// [`end_part`] of a track for the clip at `video`. 0.8.0 wrote no note: when it died, a clip made of
/// another one was published without its track.
fn end_unnoted(part: HeldFile, video: &Path) -> io::Result<bool> {
    let Some(clip) = owner(video)? else { return part.delete().map(|()| true) };
    let Ok(_lock) = ClipLock::take_within(clip, Some(Duration::ZERO)) else { return Ok(false) };
    let own = read_own(clip, video)?;
    let is_its = own.source_clip.is_some() && !own.input_removed;
    give_or_drop(part, video, is_its).map(|()| true)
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
