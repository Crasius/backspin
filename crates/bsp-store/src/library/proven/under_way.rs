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
//! it when the program dies.
//!
//! **Nobody's video, track or sidecar is deleted here.** What was noted and what the disk has may differ for
//! reasons nobody can tell: a sync program, a backup, the user. So files are only moved, through their
//! hold ([`HeldFile`]) and to names that are free. Four things can come of a note:
//!
//! - It is clear, and the clip is whole. The note goes.
//! - It is clear, but a file it names is nowhere: a folder that is copied or synchronised arrives file by
//!   file. The note waits ([`Ended::Waits`]) and holds up nobody. New work on its clip gives it the name
//!   the user sees.
//! - It cannot be told or done now, because somebody has a file open or a drive does not answer. All
//!   stays as it is, the look says so ([`ScanNote`]), and the next one tries again ([`Stuck::ForNow`]).
//! - Nobody will ever tell ([`Stuck::ForGood`]). The files stay where they are, and the note becomes one
//!   the user sees ([`set_aside`]): the library lists it as a file it cannot read, until they delete it.
//!   Nothing waits for it any more.
//!
//! The work:
//!
//! - **A rename** ([`UnderWay::rename`]) is ended where the sidecar is: under the old name every file
//!   goes back to it, under the new one the others follow. The sidecar moves last, so the way back
//!   is the usual one. A file follows only when it is the one that was noted ([`Noted`]): a clip that was
//!   saved under one of the names since keeps all of its files.
//! - **The input track of a new clip** ([`UnderWay::track`]): the clip was published with it, so it gets
//!   it. Where another clip has the name by now, or a track, or the user removed the track, it gets a name
//!   the user sees ([`track_aside`]).
//! - **Another video in the place of a clip's own** ([`UnderWay::replace`], [`swap`]): the sidecar says
//!   which of the two the clip is. The other one becomes a clip beside it.
//!
//! **A video that never got its name** ([`end_parts`]) goes when it was not written to its end and nobody has
//! it open: nothing plays it, and it never was a clip's. One that was written to its end may be all there is of
//! a moment, so it gets a name the user sees. The recorder has its own on record and makes clips of them at
//! its next start (`bsp-engine`, module `recording::state`). It asks for each by itself
//! ([`end_nameless`]): a look may not come to its end, and leaves what somebody has open to the next one
//! without a word, but a record may go only when its video is known to be nowhere.
//!
//! **What 0.8.0 left** is ended as it would have ended it. It wrote its renames into its catalogue
//! ([`end_rename_of`]) and nothing of a track or of another video.

mod swap;

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bsp_model::ids::ClipId;
use bsp_model::unfinished;
use serde::{Deserialize, Serialize};

use super::{FileIdentity, HeldFile, NotProven, Noted, held, owner, read_own};
use crate::library::input::{self, input_path};
use crate::library::lock::ClipLock;
use crate::library::ops::{ClipName, claim, file_name};
use crate::library::{ScanNote, ScanProblem, picture};
use crate::{at_path, atomic};

pub(in crate::library) use swap::Version;

/// What a note's name ends in: `.<clip>.unfinished`.
const ENDING: &str = ".unfinished";
/// How many files are held at once until it is known that no note names them.
const PARTS_AT_ONCE: usize = 64;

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
    Replace(Box<swap::Swap>),
}

/// Why work stays as it is (module doc).
#[derive(Debug)]
enum Stuck {
    ForNow(io::Error),
    ForGood(&'static str),
}

/// What came of work that was looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    /// All of it stands.
    Done,
    /// A file is still to come (module doc). `has_changed`: another one has its place now.
    Waits { has_changed: bool },
}

impl From<io::Error> for Stuck {
    fn from(error: io::Error) -> Self {
        Self::ForNow(error)
    }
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

    /// The clip at `video` goes from the first of its `versions` to the other: their videos and tracks have the
    /// places one after the other, and once the new ones have them, the sidecar is written. The caller
    /// holds the clip's lock and has moved nothing yet.
    pub fn replace(clip: ClipId, video: &Path, versions: [Version; 2]) -> io::Result<Self> {
        let work = swap::Swap::new(video, versions)?;
        Self::note(clip, video, &Work::Replace(Box::new(work)))
    }

    /// Writes `work` down, whole before it has its name, and keeps it open.
    fn note(clip: ClipId, video: &Path, work: &Work) -> io::Result<Self> {
        let path = note_of(clip, video);
        let words = serde_json::to_vec_pretty(work)?;
        // One that waits: the caller ended what could be ended.
        if let Some(waits) = held(&path)? {
            let folder = path.parent().unwrap_or(&path);
            set_aside(waits, (clip, folder), "other work on the clip began")?;
        }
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
        self.over_with(Vec::new());
    }

    /// [`Self::over`], and `files` have no use any more. They go in one with the note, or all of them stay
    /// and it says whose they are.
    pub fn over_with(self, mut files: Vec<HeldFile>) {
        files.push(self.note);
        if let Err(error) = HeldFile::delete_all(files) {
            tracing::warn!("What work that is over leaves stays for the next look: {error}");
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
/// that never became a clip's. The videos whose clips have other files than before, or may have; what is
/// still written down is in `left`.
pub(in crate::library) fn end_all(
    notes: &[PathBuf],
    parts: &[PathBuf],
    left: &mut Vec<ScanNote>,
) -> Vec<PathBuf> {
    let mut changed = Vec::new();
    for note in notes {
        match end(note) {
            Ok(mut ended) => changed.append(&mut ended),
            Err(error) => {
                tracing::warn!("{} is left for the next look: {error}", file_name(note));
                let problem = ScanProblem::Unreadable(error.to_string());
                left.push(ScanNote { path: note.clone(), problem });
            }
        }
    }
    for parts in parts.chunks(PARTS_AT_ONCE) {
        match end_parts(parts) {
            Ok(mut ended) => changed.append(&mut ended),
            Err(error) => tracing::warn!("Half files are left for the next look: {error}"),
        }
    }
    changed
}

/// Ends the work of the note at `path`; none while its program is at it.
fn end(path: &Path) -> io::Result<Vec<PathBuf>> {
    let clip = clip_of(&name_of(path)?).ok_or(io::ErrorKind::InvalidFilename)?;
    let Ok(_lock) = ClipLock::take_within(clip, Some(Duration::ZERO)) else {
        return Ok(Vec::new());
    };
    end_held(clip, path)
}

/// Ends what a program that died left of the clip `clip`, whose video is, or was, at `video`, for a
/// caller that has the clip's lock. An error when that cannot be done now, or when a program on another
/// PC is at it.
pub(in crate::library) fn end_of(clip: ClipId, video: &Path) -> io::Result<()> {
    end_held(clip, &note_of(clip, video)).map(drop)
}

/// [`end`] under the clip's lock.
fn end_held(clip: ClipId, path: &Path) -> io::Result<Vec<PathBuf>> {
    // Its program may have ended it just before the lock was free.
    let Some(note) = held(path)? else { return Ok(Vec::new()) };
    let folder = path.parent().unwrap_or(path);
    let (mut videos, ended) = match serde_json::from_reader(io::BufReader::new(note.file())) {
        Ok(Work::Rename { was, becomes, files }) => {
            let names = [was, becomes].map(|own| video_in(folder, &own));
            let ended = end_rename(clip, &names, &files);
            (names.to_vec(), ended)
        }
        Ok(Work::Track { of, part }) => {
            let video = video_in(folder, &of);
            let part = held(&folder.join(part))?;
            let ended = part.map_or(Ok(()), |part| end_track(clip, &video, part));
            (vec![video], ended.map(|()| Ended::Done).map_err(Stuck::from))
        }
        Ok(Work::Replace(own)) => {
            let place = own.place(clip, folder)?;
            let ended = own.end(clip, &place);
            (vec![place], ended)
        }
        // A copy of the folder that was broken off.
        Err(error) if error.is_syntax() || error.is_eof() => {
            (Vec::new(), Err(Stuck::ForGood("it is not whole")))
        }
        // The drive does not answer, or a later Backspin wrote it in its own words.
        Err(error) => return Err(error.into()),
    };
    match ended {
        Ok(Ended::Done) => {
            note.delete()?;
            tracing::info!("Ended what a program that died began with clip {clip}.");
        }
        Ok(Ended::Waits { has_changed: true }) => {}
        Ok(Ended::Waits { has_changed: false }) => videos.clear(),
        Err(Stuck::ForGood(why)) => videos.push(set_aside(note, (clip, folder), why)?),
        Err(Stuck::ForNow(error)) => return Err(error),
    }
    Ok(videos)
}

/// Gives the note of work that nobody can end a name the user sees (module doc), the one of the sidecar
/// of the video that comes back.
fn set_aside(
    mut note: HeldFile,
    (clip, folder): (ClipId, &Path),
    why: &str,
) -> io::Result<PathBuf> {
    let name = free_name(folder, &format!("Unfinished work on clip {clip}"), &clip.to_string())?;
    let told = name.video().with_extension("json");
    note.rename(&told).map_err(|error| at_path(error, &told))?;
    tracing::warn!("Nobody can end the work in {}: {why}.", file_name(&told));
    Ok(name.video().to_owned())
}

/// The video of the stem `stem` in `folder`.
fn video_in(folder: &Path, stem: &str) -> PathBuf {
    folder.join(format!("{stem}.mp4"))
}

/// Whether the sidecar beside `video` is the one of `clip`; an error when that cannot be told now.
fn has_sidecar(clip: ClipId, video: &Path) -> io::Result<bool> {
    match read_own(clip, video) {
        Ok(_) => Ok(true),
        Err(NotProven::CannotTell(error)) => Err(error),
        Err(_) => Ok(false),
    }
}

/// From which of two `names` the files of `clip` go to which, by the one its sidecar has; `None` when it
/// has neither. An error when that cannot be told now.
fn way(
    clip: ClipId,
    [was, becomes]: &[PathBuf; 2],
    video: Option<Noted>,
) -> Result<Option<[&Path; 2]>, Stuck> {
    let (was, becomes) = (was.as_path(), becomes.as_path());
    Ok(match (has_sidecar(clip, was)?, has_sidecar(clip, becomes)?) {
        (true, false) => Some([becomes, was]),
        (false, true) => Some([was, becomes]),
        (false, false) => None,
        // Somebody copied it. The clip is where its video is.
        (true, true) if video.is_some() && Noted::at(becomes)? == video => Some([was, becomes]),
        (true, true) if video.is_some() && Noted::at(was)? == video => Some([becomes, was]),
        (true, true) => return Err(Stuck::ForGood("the clip's sidecar is under both names")),
    })
}

/// Brings the `files` of `clip` under the one of its two `names` that its sidecar has.
fn end_rename(
    clip: ClipId,
    names: &[PathBuf; 2],
    files: &[(String, Noted)],
) -> Result<Ended, Stuck> {
    let video = files.iter().find(|(kind, _)| kind == "mp4").map(|(_, own)| *own);
    let Some([from, to]) = way(clip, names, video)? else {
        // It was deleted or taken elsewhere since, or it is still to come.
        return Ok(Ended::Waits { has_changed: false });
    };
    let is_anothers = owner(from)?.is_some_and(|own| own != clip);
    let (mut waits, mut has_changed) = (false, false);
    for (kind, noted) in files {
        let (from, to) = (from.with_extension(kind), to.with_extension(kind));
        if kind == picture::EXTENSION {
            picture_follows(&from, &to, Some(*noted));
            continue;
        }
        let Some(mut own) = held(&from)? else {
            waits |= !to.exists();
            continue;
        };
        let is_its = !is_anothers && Noted::of(own.file())? == *noted;
        match (is_its, to.exists()) {
            (true, false) => {
                own.rename(&to).map_err(|error| at_path(error, &to))?;
                has_changed = true;
            }
            // Another clip's, as long as this one has its own.
            (false, true) => {}
            _ => return Err(Stuck::ForGood("nobody can tell whose a file of the clip is")),
        }
    }
    Ok(if waits { Ended::Waits { has_changed } } else { Ended::Done })
}

/// The picture at `from`, the one that was `noted` where somebody did, gets the name `to` when that has
/// none. It is made again for any clip, so whatever stands in its way is no reason to wait.
fn picture_follows(from: &Path, to: &Path, noted: Option<Noted>) {
    let follow = || -> io::Result<()> {
        let Some(mut own) = held(from)? else { return Ok(()) };
        if noted.is_some_and(|noted| Noted::of(own.file()).ok() != Some(noted)) {
            return Ok(());
        }
        if to.exists() { Ok(()) } else { own.rename(to) }
    };
    if let Err(error) = follow() {
        tracing::warn!("{} stays without its clip: {error}", file_name(from));
    }
}

/// Ends the rename of `clip` from the video `was` to `becomes` that a program of 0.8.0 wrote down, as it
/// would have: the sidecar moved after all but the picture, so only that one may still have to follow.
/// `false` as long as nobody can: its folder is away or another one, or a program is at one of the names.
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
    if has_sidecar(clip, becomes)? {
        // Where another clip has the old name by now, the picture is its.
        if matches!(owner(was), Ok(None)) {
            let [from, to] = [was, becomes].map(|own| own.with_extension(picture::EXTENSION));
            picture_follows(&from, &to, None);
        }
        return Ok(true);
    }
    if !has_sidecar(clip, was)? {
        return Ok(false);
    }
    // It is just being saved.
    let Some(_nobody_writes) = claim(becomes)? else { return Ok(false) };
    // Else another clip has the name by now, and the files are its.
    if owner(becomes)?.is_some() {
        return Ok(true);
    }
    for kind in ["mp4", input::EXTENSION] {
        let (from, to) = (becomes.with_extension(kind), was.with_extension(kind));
        if let Some(mut own) = held(&from)?.filter(|_| !to.exists()) {
            own.rename(&to).map_err(|error| at_path(error, &to))?;
        }
    }
    Ok(true)
}

/// A free name in `folder`, of `stem` or, where that is too long or all of its names are taken, of the
/// `short` one.
fn free_name(folder: &Path, stem: &str, short: &str) -> io::Result<ClipName> {
    ClipName::take(folder, stem).or_else(|_| ClipName::take(folder, short))
}

/// Whether the names `a` and `b` are of one file, as those are that differ only in their case.
pub(in crate::library) fn is_one_file(a: &Path, b: &Path) -> bool {
    FileIdentity::at(a).is_ok_and(|own| FileIdentity::at(b).is_ok_and(|other| own == other))
}

/// Gives `clip`, when it is the one at `video`, the file `part` as the track it was published with; else that
/// goes aside.
fn end_track(clip: ClipId, video: &Path, part: HeldFile) -> io::Result<()> {
    let is_its = match read_own(clip, video) {
        Ok(own) => !own.input_removed,
        Err(NotProven::CannotTell(error)) => return Err(error),
        Err(_) => false,
    };
    let track = input_path(video);
    track_to(part, is_its.then_some(track.as_path()), video)
}

/// The input track `own` gets the place `to`, or goes aside when there is none, or another track has it.
fn track_to(mut own: HeldFile, to: Option<&Path>, video: &Path) -> io::Result<()> {
    match to.filter(|to| !to.exists()) {
        Some(to) => own.rename(to).map_err(|error| at_path(error, to)),
        None => track_aside(own, video),
    }
}

/// Gives the input track `own`, which nobody can assign and which came from the clip at `video`, a name the
/// user sees.
fn track_aside(mut own: HeldFile, video: &Path) -> io::Result<()> {
    let folder = video.parent().unwrap_or(video);
    let name = free_name(folder, &format!("Input track of {}", stem_of(video)?), "Input track")?;
    let to = input_path(name.video());
    own.rename(&to).map_err(|error| at_path(error, &to))?;
    tracing::warn!("Nobody can tell which clip the input track {} is of.", file_name(&to));
    Ok(())
}

/// Ends the files at `paths`, all in one folder, that never became a clip's; the videos of the clips that
/// may have got one. One that a note names is that one's to end.
fn end_parts(paths: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
    // Whoever still writes one has it open.
    let parts: Vec<HeldFile> = paths.iter().filter_map(|own| HeldFile::open(own).ok()).collect();
    let folder = parts.first().and_then(|own| own.path().parent());
    let Some(folder) = folder.map(Path::to_owned) else { return Ok(Vec::new()) };
    // Its program wrote its note while it had it open. So one that names it is here by now, also when
    // it was not yet when the folder was listed.
    let mut noted = String::new();
    for item in fs::read_dir(&folder)? {
        let item = item?;
        if item.file_name().to_str().is_some_and(is_note) {
            noted += &fs::read_to_string(item.path())?;
        }
    }
    let mut videos = Vec::new();
    for part in parts {
        let name = name_of(part.path())?;
        if noted.contains(&name) {
            continue;
        }
        let video = input::part_of(&name).map(|stem| video_in(&folder, stem));
        let ended = match &video {
            Some(video) => end_unnoted(part, video),
            None => end_video(part, &folder, &name),
        };
        match ended {
            Ok(()) => videos.extend(video),
            Err(error) => tracing::warn!("{name} is left for the next look: {error}"),
        }
    }
    Ok(videos)
}

/// Ends the video that was to be at `video` and never got its name (module doc); whether one is there
/// then. An error while nobody can tell: somebody has it open, or its folder does not list.
pub fn end_nameless(video: &Path) -> io::Result<bool> {
    let (folder, stem) = (video.parent().unwrap_or(video), stem_of(video)?);
    for item in fs::read_dir(folder).map_err(|error| at_path(error, folder))? {
        let item = item.map_err(|error| at_path(error, folder))?;
        // One that is no Unicode is none of ours.
        let Ok(name) = item.file_name().into_string() else { continue };
        let is_its = unfinished::is_one(&name) && unfinished::clip_of(&name) == stem;
        if is_its && let Some(own) = held(&item.path())? {
            end_video(own, folder, &name)?;
        }
    }
    video.try_exists().map_err(|error| at_path(error, video))
}

/// Ends the video `own` in `folder` that never got its name; `name` is its hidden one. One that was written to its
/// end gets a name the user sees.
fn end_video(mut own: HeldFile, folder: &Path, name: &str) -> io::Result<()> {
    if !unfinished::is_whole(own.file())? {
        return own.delete();
    }
    let free = free_name(folder, unfinished::clip_of(name), "Clip")?;
    own.rename(free.video()).map_err(|error| at_path(error, free.video()))?;
    tracing::warn!("A program died before its video {} was a clip.", file_name(free.video()));
    Ok(())
}

/// Ends the track `part` for the clip at `video`. 0.8.0 wrote no note: when it died, a clip made of
/// another one was published without its track.
fn end_unnoted(part: HeldFile, video: &Path) -> io::Result<()> {
    let Some(clip) = owner(video)? else { return track_aside(part, video) };
    let _lock = ClipLock::take_within(clip, Some(Duration::ZERO))?;
    let own = read_own(clip, video)?;
    let (track, is_its) = (input_path(video), own.source_clip.is_some() && !own.input_removed);
    track_to(part, is_its.then_some(track.as_path()), video)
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
#[path = "before_tests.rs"]
mod before_tests;
#[cfg(test)]
#[path = "under_way_tests.rs"]
mod tests;
