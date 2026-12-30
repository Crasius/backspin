//! A clip copied into a folder outside the library (a disk, a USB drive, a NAS): the video, the
//! sidecar, the picture, the recorded input and the films over it, in the layout and with the names a clips folder has
//! (`<folder>\<game>\<clip>.mp4`), so the folder can be opened as one later.
//!
//! - **A clip's name in the folder** is the one it has here, else that name with ` (2)`, ` (3)`,
//!   ... (`Slot`). A name belongs to the clip when the sidecar there has its id. A name with any
//!   other file is someone else's and stays as it is, and so does a video of the clip that is not
//!   the one that goes there now.
//! - **Whole or not there.** The video goes to a temp name, written past Windows' cache, and is
//!   flushed and looked at: its length and its time ([`copy_to_folder`]). So does each film, which may be
//!   as large. Then the sidecar takes the name, the picture, the input track and the films follow, and the
//!   video's rename comes last. So a video under
//!   a clip's name is a whole one, whatever cut the copy off, and a copy that starts again goes on
//!   under the name it took. The names are taken with `create_new`, which never replaces a file
//!   another program put there meanwhile.
//! - **There already** ([`find_in_folder`]): the clip's own sidecar with a video of the same length
//!   and time. The time tells it from a copy another program did not finish, and may be
//!   `TIME_SLACK_MS` off, since a FAT drive keeps two seconds.
//! - **Proven** ([`prove_in_folder`]) before anything is deleted because of the copy, and only then:
//!   the video in the folder is read whole past Windows' cache and compared with the one here at that
//!   moment, what belongs to the clip is made complete, the films compared as the video is, and all of it
//!   is flushed under its names. A rename alone may still be in a cache when the power goes, and the copy at
//!   the place the clip leaves is deleted on this yes.
//! - **Brought up to date** ([`renew_in_folder`]) before the clip leaves the library: the user may
//!   have tagged it since the proof.
//! - **The folder that is away** ([`CopyError::Away`]) is told from a clip that does not go: the
//!   folder itself is never created.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use bsp_model::clip::Sidecar;
use bsp_model::clip::overlay::films::FilmId;
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use serde::Deserialize;

use crate::library::films::{self, film_path};
use crate::library::input::input_path;
use crate::library::picture::picture_path;
use crate::library::{ClipEntry, wall_time};
use crate::paths::game_folder_name;
use crate::{at_path, atomic};

/// Bytes moved per call: a stop is taken between two calls (our own).
const STEP: usize = 1 << 22;
/// What an unbuffered read needs its buffer aligned to: a sector, at most 4 KiB on the disks
/// Windows serves \[docs: File Buffering\].
const SECTOR: usize = 4096;
/// `FILE_FLAG_NO_BUFFERING` and `FILE_FLAG_SEQUENTIAL_SCAN` of `CreateFileW`.
const PAST_THE_CACHE: u32 = 0x2000_0000 | 0x0800_0000;
/// How far a copy's time may be off (module doc).
const TIME_SLACK_MS: u64 = 2_000;
/// Names tried for one clip (our own).
const MAX_NAMES: u32 = 999;

/// Hears how many bytes of the video went, all of them while a film goes; `false` stops the work.
pub type Told<'a> = &'a dyn Fn(u64) -> bool;
/// Whether the file at the second path is the film at the first.
type Likeness<'a> = &'a dyn Fn(&Path, &Path) -> io::Result<bool>;

/// Why a clip did not go to the folder.
#[derive(Debug)]
pub enum CopyError {
    /// The folder itself cannot be reached.
    Away(io::Error),
    /// Its drive is full.
    Full,
    Stopped,
    /// This clip does not go.
    Failed(io::Error),
}

/// What a name in the folder holds (module doc).
enum Slot {
    Free,
    /// The clip's sidecar, and its video with length and time when one is there.
    Own(Option<(ByteSize, WallTime)>),
    Other,
}

/// Whether the folder `root` can be reached now.
pub fn reach_folder(root: &Path) -> Result<(), CopyError> {
    match fs::metadata(root) {
        Ok(found) if found.is_dir() => Ok(()),
        Ok(_) => Err(CopyError::Away(io::ErrorKind::NotADirectory.into())),
        Err(error) => Err(CopyError::Away(error)),
    }
}

/// The video of the clip `entry` in the folder `root` when it is there already (module doc).
pub fn find_in_folder(root: &Path, entry: &ClipEntry) -> Result<Option<PathBuf>, CopyError> {
    reach_folder(root)?;
    Ok(taken(root, entry).find(|video| is_whole(&slot(video, entry.id), entry)))
}

/// Copies the clip `entry`, whose video is here, into the folder `root` with `sidecar` as its
/// sidecar there (module doc); where its video is then.
pub fn copy_to_folder(
    root: &Path,
    entry: &ClipEntry,
    sidecar: &Sidecar,
    told: Told<'_>,
) -> Result<PathBuf, CopyError> {
    reach_folder(root)?;
    let dir = root.join(game_folder_name(&entry.sidecar.game));
    fs::create_dir_all(&dir).map_err(|error| failed(root, at_path(error, &dir)))?;
    let temp = dir.join(format!(".{}.tmp", entry.id));
    let films: Vec<_> = sidecar.films().ids().map(|film| staged(&dir, entry.id, film)).collect();
    let stage = || {
        let films = sidecar.films().ids().zip(&films);
        let films = films.map(|(film, temp)| (film_path(&entry.video_path, film), temp));
        let mut here = films.filter(|(film, _)| film.exists());
        here.try_for_each(|(film, temp)| write(&film, temp, &|_| told(entry.size.as_bytes())))
    };
    let placed = write(&entry.video_path, &temp, told)
        .and_then(|()| stage())
        .and_then(|()| place(root, (entry, sidecar), &temp));
    if placed.is_err() {
        // The next copy of the clip writes over them, and every reader skips the names.
        for temp in films.iter().chain([&temp]) {
            let _left_behind = fs::remove_file(temp);
        }
    }
    placed.map_err(|error| failed(root, error))
}

/// Whether the folder `root` holds the video of `entry` byte by byte as it is here (module doc);
/// if so, `sidecar` and what else belongs to the clip are there too.
pub fn prove_in_folder(
    root: &Path,
    entry: &ClipEntry,
    sidecar: &Sidecar,
    told: Told<'_>,
) -> Result<bool, CopyError> {
    reach_folder(root)?;
    let prove = || -> io::Result<bool> {
        for video in taken(root, entry) {
            let is_there = is_whole(&slot(&video, entry.id), entry);
            if is_there && is_same(&entry.video_path, &video, told)? {
                let on = |_| told(entry.size.as_bytes());
                let is_film =
                    |film: &Path, own: &Path| Ok(looks(film, own)? && is_same(film, own, &on)?);
                settle(&video, (entry, sidecar), (&is_film, &on))?;
                return Ok(true);
            }
        }
        Ok(false)
    };
    prove().map_err(|error| failed(root, error))
}

/// Writes `sidecar` and what else belongs to the clip `entry` to its copy in the folder `root` as
/// it is here now (module doc); fails when the folder does not have the clip.
pub fn renew_in_folder(root: &Path, entry: &ClipEntry, sidecar: &Sidecar) -> Result<(), CopyError> {
    let video = find_in_folder(root, entry)?
        .ok_or_else(|| CopyError::Failed(at_path(io::ErrorKind::NotFound.into(), root)))?;
    settle(&video, (entry, sidecar), (&looks, &|_| true)).map_err(|error| failed(root, error))
}

/// The videos the clip `entry` may be in the folder `root`, by its names there in order.
fn names(root: &Path, entry: &ClipEntry) -> impl Iterator<Item = PathBuf> + use<> {
    let stem = entry.video_path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let dir = root.join(game_folder_name(&entry.sidecar.game));
    (1..=MAX_NAMES).map(move |n| {
        let name = if n == 1 { stem.clone() } else { format!("{stem} ({n})") };
        dir.join(format!("{name}.mp4"))
    })
}

/// [`names`] up to the first free one.
fn taken(root: &Path, entry: &ClipEntry) -> impl Iterator<Item = PathBuf> + use<> {
    let id = entry.id;
    names(root, entry).take_while(move |video| !matches!(slot(video, id), Slot::Free))
}

fn slot(video: &Path, id: ClipId) -> Slot {
    #[derive(Deserialize)]
    struct Named {
        id: ClipId,
    }
    let sidecar = video.with_extension("json");
    let is_own = fs::read(&sidecar).is_ok_and(|bytes| {
        serde_json::from_slice::<Named>(&bytes).is_ok_and(|named| named.id == id)
    });
    if is_own {
        // A length of zero is the name taken for a rename that did not come.
        let found = fs::metadata(video).ok().filter(|found| found.len() > 0);
        return Slot::Own(found.map(|found| {
            let modified = found.modified().map_or(WallTime::default(), wall_time);
            (ByteSize::from_bytes(found.len()), modified)
        }));
    }
    let beside = [picture_path(video), input_path(video)];
    let is_taken = video.exists()
        || sidecar.exists()
        || beside.iter().any(|path| path.exists())
        || films::of(video).is_ok_and(|films| !films.is_empty());
    if is_taken { Slot::Other } else { Slot::Free }
}

fn is_whole(slot: &Slot, entry: &ClipEntry) -> bool {
    let Slot::Own(Some((size, modified))) = slot else { return false };
    let off = modified.as_unix_millis().abs_diff(entry.modified.as_unix_millis());
    *size == entry.size && off <= TIME_SLACK_MS
}

/// Gives the whole copy `temp` its name in the folder, after what belongs to it (module doc).
fn place(
    root: &Path,
    (entry, sidecar): (&ClipEntry, &Sidecar),
    temp: &Path,
) -> io::Result<PathBuf> {
    for video in names(root, entry) {
        let is_ours = match slot(&video, entry.id) {
            Slot::Own(there) => there.is_none(),
            Slot::Free => takes(&video.with_extension("json"))?,
            Slot::Other => false,
        };
        if !is_ours {
            continue;
        }
        complete(&video, (entry, sidecar), (&looks, &|_| true))?;
        let is_taken_before = fs::metadata(&video).is_ok_and(|found| found.len() == 0);
        if is_taken_before || takes(&video)? {
            fs::rename(temp, &video).map_err(|error| at_path(error, &video))?;
            return Ok(video);
        }
    }
    Err(at_path(io::ErrorKind::AlreadyExists.into(), temp))
}

/// Takes the name `path` with an empty file; whether it was free.
fn takes(path: &Path) -> io::Result<bool> {
    match File::create_new(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(at_path(error, path)),
    }
}

/// Writes what belongs to the clip `entry` beside its `video` in the folder, whose name is the
/// clip's: `sidecar`, the picture, the input track and the films it has here. A film that is there already,
/// as `is_film` says, stays.
fn complete(
    video: &Path,
    (entry, sidecar): (&ClipEntry, &Sidecar),
    (is_film, told): (Likeness<'_>, Told<'_>),
) -> io::Result<()> {
    let mut files = vec![(video.with_extension("json"), serde_json::to_vec_pretty(sidecar)?)];
    for beside in [picture_path, input_path] {
        let here = beside(&entry.video_path);
        match fs::read(&here) {
            Ok(bytes) => files.push((beside(video), bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(at_path(error, &here)),
        }
    }
    for (path, bytes) in files {
        if fs::read(&path).is_ok_and(|there| there == bytes) {
            continue;
        }
        atomic::write(&path, &bytes)?;
        if fs::read(&path).map_err(|error| at_path(error, &path))? != bytes {
            return Err(unlike(&path));
        }
    }
    for film in sidecar.films().ids() {
        let (here, there) = (film_path(&entry.video_path, film), film_path(video, film));
        // One that is missing here is missing there.
        if !here.exists() || is_film(&here, &there)? {
            continue;
        }
        let temp = staged(there.parent().unwrap_or(&there), entry.id, film);
        if !looks(&here, &temp)? {
            write(&here, &temp, told).inspect_err(|_| drop(fs::remove_file(&temp)))?;
        }
        fs::rename(&temp, &there).map_err(|error| at_path(error, &there))?;
        if !is_film(&here, &there)? {
            return Err(unlike(&there));
        }
    }
    Ok(())
}

/// The temp name in the folder `dir` of the film `film` over the clip `clip`.
fn staged(dir: &Path, clip: ClipId, film: FilmId) -> PathBuf {
    dir.join(format!(".{clip}.{film}.tmp"))
}

/// Whether the file at `there` has the length and the time of the one at `here`, as a whole copy has.
fn looks(here: &Path, there: &Path) -> io::Result<bool> {
    let of = |path: &Path| {
        let found = fs::metadata(path)?;
        Ok::<_, io::Error>((found.len(), wall_time(found.modified()?).as_unix_millis()))
    };
    let (own, own_time) = of(here).map_err(|error| at_path(error, here))?;
    match of(there) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        there => there.map(|(len, time)| len == own && time.abs_diff(own_time) <= TIME_SLACK_MS),
    }
}

/// [`complete`], and everything of the clip at `video` is on the folder's disk under its names.
fn settle(
    video: &Path,
    clip: (&ClipEntry, &Sidecar),
    films: (Likeness<'_>, Told<'_>),
) -> io::Result<()> {
    complete(video, clip, films)?;
    let beside = [video.with_extension("json"), picture_path(video), input_path(video)];
    let films = clip.1.films().ids().map(|film| film_path(video, film));
    for path in std::iter::once(video.to_owned()).chain(beside).chain(films) {
        // Windows flushes a file only through a handle that may write.
        match OpenOptions::new().write(true).open(&path) {
            Ok(file) => flush(&path, &file).map_err(|error| at_path(error, &path))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound && path != video => {}
            Err(error) => return Err(at_path(error, &path)),
        }
    }
    Ok(())
}

/// Copies `from` to `temp` and flushes it (module doc). What was written is at the folder or fails
/// at once: a share that goes away takes no bytes with it that Windows still held.
fn write(from: &Path, temp: &Path, told: Told<'_>) -> io::Result<()> {
    let mut source = past_the_cache(OpenOptions::new().read(true), from)?;
    let found = source.metadata()?;
    let mut writes = OpenOptions::new();
    let writes = writes.write(true).create(true).truncate(true);
    let mut copy = past_the_cache(writes, temp)?;
    let mut memory = Aligned::default();
    let mut gone = 0_u64;
    loop {
        go_on(told, gone)?;
        let buffer = memory.whole()?;
        let read = source.read(buffer)?;
        // Whole sectors; what is behind the video's last byte goes right after.
        copy.write_all(buffer.get(..read.next_multiple_of(SECTOR)).unwrap_or_default())?;
        gone += read as u64;
        if read < STEP {
            break;
        }
    }
    drop(copy);
    let copy = OpenOptions::new().write(true).open(temp).map_err(|error| at_path(error, temp))?;
    copy.set_len(gone)?;
    copy.set_modified(found.modified()?)?;
    flush(temp, &copy)?;
    if gone == found.len() && copy.metadata()?.len() == gone { Ok(()) } else { Err(unlike(temp)) }
}

fn past_the_cache(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
    options.custom_flags(PAST_THE_CACHE).open(path).map_err(|error| at_path(error, path))
}

/// A step's bytes from a sector's border on, as a file read or written past the cache wants them.
#[derive(Default)]
struct Aligned(Vec<u8>);

impl Aligned {
    fn whole(&mut self) -> io::Result<&mut [u8]> {
        self.0.resize(STEP + SECTOR, 0);
        let skip = self.0.as_ptr().align_offset(SECTOR);
        self.0.get_mut(skip..skip + STEP).ok_or_else(|| io::Error::other("no buffer"))
    }
}

#[cfg_attr(not(test), expect(unused_variables, reason = "the tests ask which file it was"))]
fn flush(path: &Path, file: &File) -> io::Result<()> {
    #[cfg(test)]
    tests::note_flushed(path);
    #[cfg(any(test, feature = "test-support"))]
    if bsp_model::scratch::is_declared() {
        return Ok(());
    }
    file.sync_all()
}

/// Whether `copy`, read from its disk and not from Windows' cache, holds what `from` holds.
fn is_same(from: &Path, copy: &Path, told: Told<'_>) -> io::Result<bool> {
    let mut source = File::open(from).map_err(|error| at_path(error, from))?;
    let mut there = past_the_cache(OpenOptions::new().read(true), copy)?;
    let length = source.metadata()?.len();
    if there.metadata()?.len() != length {
        return Ok(false);
    }
    let mut memory = Aligned::default();
    let buffer = memory.whole()?;
    let mut expected = vec![0_u8; STEP];
    let mut gone = 0_u64;
    loop {
        go_on(told, gone)?;
        let read = there.read(buffer)?;
        let expected = expected.get_mut(..read).unwrap_or_default();
        source.read_exact(expected)?;
        if buffer.get(..read) != Some(&*expected) {
            return Ok(false);
        }
        gone += read as u64;
        // An unbuffered read stops short only at the file's end.
        if read < STEP {
            break;
        }
    }
    Ok(gone == length)
}

fn go_on(told: Told<'_>, gone: u64) -> io::Result<()> {
    if told(gone) { Ok(()) } else { Err(io::ErrorKind::Interrupted.into()) }
}

fn unlike(path: &Path) -> io::Error {
    let what = "the file is not what was written";
    at_path(io::Error::new(io::ErrorKind::InvalidData, what), path)
}

/// Why the work in the folder `root` ended with `error` (module doc, The folder that is away).
fn failed(root: &Path, error: io::Error) -> CopyError {
    match error.kind() {
        io::ErrorKind::Interrupted => CopyError::Stopped,
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => CopyError::Full,
        _ => match reach_folder(root) {
            Err(away) => away,
            Ok(()) => CopyError::Failed(error),
        },
    }
}

#[cfg(test)]
#[path = "folder_measure.rs"]
mod measure;
#[cfg(test)]
#[path = "folder_tests.rs"]
mod tests;
