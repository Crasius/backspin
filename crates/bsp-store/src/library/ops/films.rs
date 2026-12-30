//! The files of the pictures and videos over a clip (`bsp_model::clip::overlay::films`): `<stem>.film-<id>` beside
//! its video (rule `desktop`, Clip library).
//!
//! - **Whose they are.** Every one under a clip's name is that clip's ([`of`]), also one its sidecar does
//!   not name: a version that knows no films rewrote it, or a program died between the file and its entry. A
//!   rename takes all of them along and a delete deletes them ([`crate::library::rename`],
//!   [`crate::library::delete_clips`]). A
//!   film whose file is missing is a state and no error.
//! - **Nobody writes into one** that has its name, for it may be the very file of a clip's video. A film
//!   made of a clip of the library, and one of a clip that a new clip is made of, is a second name of the same
//!   file where the drive can give one: no time, no room. That is safe because no program of Backspin writes
//!   into a finished video either; a cut puts another one in its place ([`crate::library::cut_video`]). Where the
//!   drive cannot, it is a copy, and so is one of any other file, which its own program may write.
//! - **Whole or not there.** A copy has a hidden name until all of it is there, and goes with its program
//!   (`bsp_model::unfinished`) or when it cannot get its own name.
//! - **The file comes before its entry and goes after it.** Who dies in between leaves a file that goes with
//!   its clip.
//! - **A look many clips follow** has its files in one place for all of them ([`shelf`]).

pub mod shelf;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_model::clip::overlay::films::{FilmId, Films};
use bsp_model::ids::ClipId;
use bsp_model::unfinished::Unfinished;
use bsp_model::units::ByteSize;
use windows::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};

use super::file_name;
use crate::library::ClipEntry;
use crate::library::catalogue::{Catalogue, names};
use crate::library::input::Source;
use crate::library::proven::{FileIdentity, HeldFile};
use crate::{at_path, platform};

/// The largest file [`take`] copies: a whole recording beside a clip would fill the drive (our own).
pub const MOST_COPIED: ByteSize = ByteSize::from_gib(2);
/// What a copy leaves free on the drive, for the clips to come (our own).
const LEFT_FREE: ByteSize = ByteSize::from_gib(1);
/// Bytes copied per call: a stop is taken between two calls (our own).
const STEP: usize = 1 << 20;

/// Hears how many bytes went; `false` stops the work.
pub type Told<'a> = &'a dyn Fn(u64) -> bool;

/// Where the file of the film `id` over the clip whose video is `video` lies.
pub fn film_path(video: &Path, id: FilmId) -> PathBuf {
    video.with_extension(id.extension())
}

/// The films' files of the clip whose video is, or was, at `video` (module doc, Whose they are).
pub fn of(video: &Path) -> io::Result<Vec<PathBuf>> {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem()) else {
        return Ok(Vec::new());
    };
    let stem = stem.to_string_lossy();
    let found =
        platform::names_from(dir, &format!("{stem}.film-")).map_err(|error| at_path(error, dir))?;
    let is_its = |name: &PathBuf| {
        let own =
            |part: Option<&std::ffi::OsStr>| part.map(|own| own.to_string_lossy().into_owned());
        own(name.file_stem()).is_some_and(|own| names::key(&own) == names::key(&stem))
            && own(name.extension()).is_some_and(|own| FilmId::of_extension(&own).is_some())
    };
    Ok(found.into_iter().map(PathBuf::from).filter(is_its).map(|name| dir.join(name)).collect())
}

/// [`of`], each held.
pub(in crate::library) fn held(video: &Path) -> io::Result<Vec<HeldFile>> {
    let mut all = Vec::new();
    for path in of(video)? {
        match HeldFile::open(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            held => all.push(held.map_err(|error| at_path(error, &path))?),
        }
    }
    Ok(all)
}

/// What a film is made of.
#[derive(Clone, Copy, Debug)]
pub enum Origin<'a> {
    /// The video of a clip of the library.
    Clip(&'a ClipEntry),
    /// Any other file, which is copied.
    File(&'a Path),
    /// This, the whole of a file made for it.
    Made(&'a [u8]),
}

/// Puts the film `id`, a new one, beside the video of `clip` (module doc); its entry is the caller's to
/// write, once this is through. `told` hears of a copy only. `Interrupted` is its stop, `FileTooLarge` a file
/// above [`MOST_COPIED`] and `StorageFull` a drive without the room for it.
pub fn take(
    library: &Arc<Catalogue>,
    clip: &ClipEntry,
    (id, origin): (FilmId, Origin<'_>),
    told: Told<'_>,
) -> io::Result<()> {
    let beside = || {
        let (lock, now) = library.find_locked(clip.id, &clip.video_path)?;
        let now = now.ok_or_else(|| at_path(io::ErrorKind::NotFound.into(), &clip.video_path))?;
        let film = film_path(&now.entry.video_path, id);
        // Nobody writes into one that is there.
        if film.try_exists().map_err(|error| at_path(error, &film))? {
            return Err(at_path(io::ErrorKind::AlreadyExists.into(), &film));
        }
        Ok::<_, io::Error>((lock, film))
    };
    let from = match origin {
        Origin::Clip(own) => {
            let mut source = Source::of(Arc::clone(library), own.id, &own.video_path);
            let (video, path) = source.video()?;
            let (_lock, film) = beside()?;
            if named_again((&video, path), &film)? {
                return Ok(());
            }
            video
        }
        Origin::File(path) => {
            // Nobody changes it on the way.
            let mut read = OpenOptions::new();
            read.read(true).share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0);
            read.open(path).map_err(|error| at_path(error, path))?
        }
        Origin::Made(bytes) => {
            let (_lock, film) = beside()?;
            return made(bytes, &film);
        }
    };
    let film = film_path(&clip.video_path, id);
    let free = platform::free_space(&film).ok().map(ByteSize::as_bytes);
    may_copy(from.metadata()?.len(), free).map_err(|error| at_path(error, &film))?;
    let copy = copied(&from, &film, told)?;
    // The clip may have got another name since.
    let (_lock, film) = beside()?;
    named(copy, &film)
}

/// Whether [`take`] copies `length` bytes to a drive with `free` ones. A drive that does not say is left to
/// the copy, which fails without harm.
fn may_copy(length: u64, free: Option<u64>) -> io::Result<()> {
    if length > MOST_COPIED.as_bytes() {
        Err(io::ErrorKind::FileTooLarge.into())
    } else if free.is_some_and(|free| free < length + LEFT_FREE.as_bytes()) {
        Err(io::ErrorKind::StorageFull.into())
    } else {
        Ok(())
    }
}

/// Gives the open file `from`, which is at the path, the second name `film`; `false` where it has to be
/// copied: the drive cannot, or the path is another file's by now.
fn named_again((from, path): (&File, &Path), film: &Path) -> io::Result<bool> {
    let own = FileIdentity::of(from)?;
    match fs::hard_link(path, film) {
        Ok(()) if FileIdentity::at(film).is_ok_and(|now| now == own) => Ok(true),
        Ok(()) => fs::remove_file(film).map(|()| false),
        Err(_) => Ok(false),
    }
}

/// A copy of the open file `from` in the folder of `film`, whole and without its name yet.
fn copied(from: &File, film: &Path, told: Told<'_>) -> io::Result<Unfinished> {
    let length = from.metadata()?.len();
    let made = Unfinished::beside(film, &mut OpenOptions::new());
    let mut copy = made.map_err(|error| at_path(error, film))?;
    let (mut from, mut memory, mut gone) = (from, vec![0; STEP], 0);
    while told(gone) {
        let read = from.read(&mut memory)?;
        if read == 0 {
            let is_whole = gone == length;
            return if is_whole { Ok(copy) } else { Err(io::ErrorKind::UnexpectedEof.into()) };
        }
        copy.write_all(memory.get(..read).unwrap_or_default())?;
        gone += read as u64;
    }
    Err(io::ErrorKind::Interrupted.into())
}

/// The file `film`, made of `bytes`.
fn made(bytes: &[u8], film: &Path) -> io::Result<()> {
    let write = || {
        let mut own = Unfinished::beside(film, &mut OpenOptions::new())?;
        own.write_all(bytes)?;
        Ok::<_, io::Error>(own)
    };
    named(write().map_err(|error| at_path(error, film))?, film)
}

/// Gives the whole `copy` the name `film`. One that cannot get it goes: what it was made of is still there, and
/// left behind a video would be taken for a clip that only lacks its name.
fn named(copy: Unfinished, film: &Path) -> io::Result<()> {
    let own = copy.path().to_owned();
    copy.becomes(film).map_err(|error| {
        if let Err(error) = fs::remove_file(&own) {
            tracing::warn!("{} stays without a name: {error}", file_name(&own));
        }
        at_path(error, film)
    })
}

/// The films' files of a new clip, which go with this unless the clip got them ([`Self::stay`]).
#[derive(Debug, Default)]
#[must_use]
pub struct Given(Vec<PathBuf>);

impl Given {
    /// The clip stands there, with its sidecar.
    pub fn stay(mut self) {
        self.0.clear();
    }
}

impl Drop for Given {
    fn drop(&mut self) {
        for film in &self.0 {
            if let Err(error) = fs::remove_file(film) {
                tracing::warn!("{} stays without a clip: {error}", file_name(film));
            }
        }
    }
}

/// Puts the files of `films` beside `video`, the one of a new clip made of the clip `clip`, whose video is, or
/// was, at `source` (module doc). A film whose file is missing there has none here, and so have all of a clip
/// that is gone. The caller holds the new clip's name and has not written its sidecar yet.
pub fn give(
    library: &Catalogue,
    (clip, source): (ClipId, &Path),
    (films, video): (&Films, &Path),
) -> io::Result<Given> {
    let mut given = Given::default();
    if films.ids().next().is_none() {
        return Ok(given);
    }
    let mut to_copy = Vec::new();
    // Under the lock none of them goes elsewhere. A copy takes long, and reads the open file.
    let (lock, now) = library.find_locked(clip, source)?;
    let Some(source) = now.map(|now| now.entry.video_path) else { return Ok(given) };
    for id in films.ids() {
        let (from, to) = (film_path(&source, id), film_path(video, id));
        let film = match File::open(&from) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            film => film.map_err(|error| at_path(error, &from))?,
        };
        if named_again((&film, &from), &to)? {
            given.0.push(to);
        } else {
            to_copy.push((film, to));
        }
    }
    drop(lock);
    for (film, to) in to_copy {
        named(copied(&film, &to, &|_| true)?, &to)?;
        given.0.push(to);
    }
    Ok(given)
}

/// Deletes the files of `films` beside the video of `entry`, but for one its sidecar names. One that
/// somebody holds stays until its clip goes, and the log says so.
pub fn remove(library: &Catalogue, entry: &ClipEntry, films: &[FilmId]) {
    if films.is_empty() {
        return;
    }
    let gone = library.find_locked(entry.id, &entry.video_path).map(|(_lock, now)| {
        let Some(now) = now.map(|now| now.entry) else { return };
        for id in films.iter().filter(|id| now.sidecar.films().ids().all(|own| own != **id)) {
            let film = film_path(&now.video_path, *id);
            match HeldFile::open(&film).and_then(HeldFile::delete) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    tracing::warn!("{} stays without its entry: {error}", file_name(&film));
                }
                _ => {}
            }
        }
    });
    if let Err(error) = gone {
        tracing::warn!("The removed films of clip {} are still here: {error}", entry.id);
    }
}

#[cfg(test)]
#[path = "films_tests.rs"]
mod tests;
