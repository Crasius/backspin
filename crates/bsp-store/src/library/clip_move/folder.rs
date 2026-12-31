//! A clip copied into a folder outside the library (a disk, a USB drive, a NAS): the video, the
//! sidecar, the picture, the recorded input and the films over it, in the layout and with the names a clips
//! folder has (`<folder>\<game>\<clip>.mp4`), so the folder can be opened as one later.
//!
//! - **A clip's name in the folder** is the one it has here, else that name with ` (2)`, ` (3)`,
//!   ... (`Slot`). A name belongs to the clip when the sidecar there has its id. A name with any
//!   other file is someone else's and stays as it is, and so does a video of the clip that is not
//!   the one that goes there now.
//! - **Whole or not there** ([`put_in_folder`]). The video goes to a temp name of this move's own, written
//!   past Windows' cache, is flushed and then held: nobody writes to it or takes its place until
//!   whoever put it there lets go. So what its proof read is what gets the name, and what still lies there
//!   when the copy at the place the clip leaves is deleted because of it. Before it gets its name the
//!   sidecar takes that, and the picture and the input track follow. So a video under a clip's name is a
//!   whole one, whatever cut the copy off, and a copy that starts again goes on under the name it took. No
//!   name is ever taken from another file.
//! - **Every film that lies here goes** (`crate::library::films`, Whose they are), also one the sidecar does
//!   not name: it leaves this PC with the clip, and it is nowhere else. One that is missing here is missing
//!   there, and where nobody can say which there are the clip does not go. A film may be as large as the
//!   video, so it goes to a temp name before the sidecar takes its own: a stop in the middle of one leaves
//!   nothing.
//! - **There already** ([`find_in_folder`]): the clip's own sidecar with a video of the same length
//!   and time. The time tells it from a copy another program did not finish, and may be
//!   `TIME_SLACK_MS` off, since a FAT drive keeps two seconds. It is what the user is told.
//! - **Proven** ([`prove_in_folder`]) before anything is deleted because of a copy that was there before: a
//!   video of the clip's length is held and the caller holds its bytes against what it knows of them. What
//!   belongs to the clip is made complete, and all of it is flushed under its names.
//! - **Brought up to date** ([`complete_in_folder`]) before the copy it came from goes and before the clip
//!   leaves the library: the user may have tagged it since the proof. What lies beside the video goes there in
//!   small pieces, however long it is, and is read back from the folder's disk and held as the video is.
//!   Which files here that was held against is said ([`Beside::taken`]): only they leave this PC with the clip
//!   (`crate::library::Trigger::MovedOut`).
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
use crate::library::{ClipEntry, HeldFile, KnownFile, wall_time};
use crate::paths::game_folder_name;
use crate::{at_path, atomic};

/// Bytes of a video moved per call: a stop is taken between two calls (our own).
const STEP: usize = 1 << 22;
/// The same for a film, and for what else lies beside the video, which is short (our own).
const FILM_STEP: usize = 1 << 20;
const SMALL_STEP: usize = 1 << 16;
/// What the work on a video holds in memory at most.
pub const MEMORY: u64 = 2 * (STEP as u64) + SECTOR as u64;
/// What an unbuffered read needs its buffer aligned to: a sector, at most 4 KiB on the disks
/// Windows serves \[docs: File Buffering\].
const SECTOR: usize = 4096;
/// `FILE_FLAG_NO_BUFFERING` and `FILE_FLAG_SEQUENTIAL_SCAN` of `CreateFileW`.
const PAST_THE_CACHE: u32 = 0x2000_0000 | 0x0800_0000;
/// How far a copy's time may be off (module doc).
const TIME_SLACK_MS: u64 = 2_000;
/// Names tried for one clip (our own).
const MAX_NAMES: u32 = 999;

/// Hears how many bytes of the file it is about went; `false` stops the work.
pub type Told<'a> = &'a dyn Fn(u64) -> bool;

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

/// What lies beside a clip's video in the folder, on its disk and held.
#[derive(Debug, Default)]
pub struct Beside {
    _there: Vec<HeldFile>,
    here: Vec<KnownFile>,
}

impl Beside {
    /// The files on this PC it holds what they do, as they were read for that.
    pub fn taken(&self) -> &[KnownFile] {
        &self.here
    }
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

/// The first video of the clip `entry` in the folder `root` that has its length: what [`prove_in_folder`]
/// asks first.
pub fn lies_in_folder(root: &Path, entry: &ClipEntry) -> Result<Option<PathBuf>, CopyError> {
    reach_folder(root)?;
    Ok(taken(root, entry).find(|video| slot(video, entry.id).len() == Some(entry.size)))
}

/// Puts the clip `entry` into the folder `root` with `sidecar` as its sidecar there (module doc). `write`
/// brings the video's bytes and its time to the path it gets, which is of the move `own` alone, and
/// `proves` says whether that is the clip's video; if not, nothing stays. `told` hears of the films over it.
/// The video under its name, held.
pub fn put_in_folder<E: From<CopyError>>(
    root: &Path,
    (entry, sidecar, own): (&ClipEntry, &Sidecar, &str),
    write: impl FnOnce(&Path) -> Result<(), E>,
    proves: impl FnOnce(&Path) -> Result<bool, E>,
    told: Told<'_>,
) -> Result<Option<HeldFile>, E> {
    reach_folder(root)?;
    let failed = |error| E::from(failed(root, error));
    let dir = root.join(game_folder_name(&entry.sidecar.game));
    fs::create_dir_all(&dir).map_err(|error| failed(at_path(error, &dir)))?;
    // Every reader skips the name.
    let temp = dir.join(format!(".{}.{own}.tmp", entry.id));
    // What an earlier try left is not known to be whole.
    let _absent = fs::remove_file(&temp);
    let mut films = Vec::new();
    let put = write(&temp).and_then(|()| {
        let mut held = hold(&temp).map_err(failed)?;
        if !proves(&temp)? {
            return Ok(None);
        }
        films = films_here(entry).map_err(failed)?;
        films
            .iter()
            .try_for_each(|(film, here)| stage(here, &staged(&dir, entry.id, *film), told))
            .and_then(|()| place(root, (entry, sidecar), &mut held, told))
            .map_err(failed)?;
        Ok(Some(held))
    });
    if !matches!(put, Ok(Some(_))) {
        let _left_behind = fs::remove_file(&temp);
    }
    // Those that did not get their names, or were there already.
    for (film, _) in films {
        let _absent = fs::remove_file(staged(&dir, entry.id, film));
    }
    put
}

/// Holds the file at `path`, which this move just wrote, once it is on its disk.
fn hold(path: &Path) -> io::Result<HeldFile> {
    let held = HeldFile::open_to_write(path, &mut OpenOptions::new());
    let held = held.map_err(|error| at_path(error, path))?;
    flush(path, held.file())?;
    Ok(held)
}

/// The video of the clip `entry` in the folder `root` that `proves` to be the one that is meant, held
/// (module doc). If there is one, `sidecar` and what else belongs to the clip are there too.
pub fn prove_in_folder<E: From<CopyError>>(
    root: &Path,
    (entry, sidecar): (&ClipEntry, &Sidecar),
    mut proves: impl FnMut(&Path) -> Result<bool, E>,
    told: Told<'_>,
) -> Result<Option<HeldFile>, E> {
    reach_folder(root)?;
    let failed = |error| E::from(failed(root, error));
    for video in taken(root, entry) {
        if slot(&video, entry.id).len() != Some(entry.size) {
            continue;
        }
        flush_all(&[&video]).map_err(failed)?;
        let held = HeldFile::open(&video).map_err(|error| failed(at_path(error, &video)))?;
        if proves(&video)? {
            drop(settle_beside(&video, (entry, sidecar), told).map_err(failed)?);
            return Ok(Some(held));
        }
    }
    Ok(None)
}

/// Writes the clip's sidecar and what else belongs to it beside its `video` in the folder `root` as it is here
/// now (module doc).
pub fn complete_in_folder(
    root: &Path,
    clip: (&ClipEntry, &Sidecar),
    video: &Path,
    told: Told<'_>,
) -> Result<Beside, CopyError> {
    settle_beside(video, clip, told).map_err(|error| failed(root, error))
}

/// Copies the video `from` to `temp` with its time, past Windows' cache: a share that goes away takes no
/// bytes with it that Windows still held.
pub fn copy_video(from: &Path, temp: &Path, told: Told<'_>) -> Result<(), CopyError> {
    write((from, STEP), temp, told).map_err(of)
}

/// Whether `copy`, read from its disk and not from Windows' cache, holds what `from` holds.
pub fn is_same_video(from: &Path, copy: &Path, told: Told<'_>) -> Result<bool, CopyError> {
    File::open(from).and_then(|from| is_same((&from, STEP), copy, told)).map_err(of)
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

impl Slot {
    /// The length of the clip's video, when one is there.
    fn len(&self) -> Option<ByteSize> {
        if let Self::Own(Some((len, _))) = self { Some(*len) } else { None }
    }
}

fn is_whole(slot: &Slot, entry: &ClipEntry) -> bool {
    let Slot::Own(Some((size, modified))) = slot else { return false };
    let off = modified.as_unix_millis().abs_diff(entry.modified.as_unix_millis());
    *size == entry.size && off <= TIME_SLACK_MS
}

/// Gives the whole copy `held` its name in the folder, after what belongs to it (module doc).
fn place(
    root: &Path,
    (entry, sidecar): (&ClipEntry, &Sidecar),
    held: &mut HeldFile,
    told: Told<'_>,
) -> io::Result<()> {
    for video in names(root, entry) {
        let is_ours = match slot(&video, entry.id) {
            Slot::Own(there) => there.is_none(),
            Slot::Free => takes(&video.with_extension("json"))?,
            Slot::Other => false,
        };
        if !is_ours {
            continue;
        }
        drop(settle_beside(&video, (entry, sidecar), told)?);
        if fs::metadata(&video).is_ok_and(|found| found.len() == 0) {
            // An earlier version took the name with an empty file.
            fs::remove_file(&video).map_err(|error| at_path(error, &video))?;
        }
        match held.rename(&video) {
            Ok(()) => return flush(&video, held.file()).map_err(|error| at_path(error, &video)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(at_path(error, &video)),
        }
    }
    Err(at_path(io::ErrorKind::AlreadyExists.into(), held.path()))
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
/// clip's: `sidecar`, the picture, the input track and the films it has here. `told` hears of the films
/// alone: the others are short.
fn settle_beside(
    video: &Path,
    (entry, sidecar): (&ClipEntry, &Sidecar),
    told: Told<'_>,
) -> io::Result<Beside> {
    let (path, json) = (video.with_extension("json"), serde_json::to_vec_pretty(sidecar)?);
    let writes = || atomic::write(&path, &json);
    let (is_on, small) = (|_gone| true, SMALL_STEP);
    let is_it = |path: &Path| Ok(is_same((json.as_slice(), small), path, &is_on)?.then_some(()));
    let (mut there, mut here) = (vec![settle(&path, writes, is_it)?.0], Vec::new());
    let mut takes = |(held, own): (HeldFile, KnownFile)| {
        there.push(held);
        here.push(own);
    };
    for beside in [picture_path, input_path] {
        let (from, to) = (beside(&entry.video_path), beside(video));
        if !fs::exists(&from).map_err(|error| at_path(error, &from))? {
            continue;
        }
        let temp = atomic::temp_path(&to)?;
        let writes = || take_the_place((&from, small), &temp, &to, &is_on);
        takes(settle(&to, writes, |to| as_here((&from, small), to, &is_on))?);
    }
    for (film, from) in films_here(entry)? {
        let to = film_path(video, film);
        let temp = staged(video.parent().unwrap_or(video), entry.id, film);
        let writes = || take_the_place((&from, FILM_STEP), &temp, &to, told);
        takes(settle(&to, writes, |to| as_here((&from, FILM_STEP), to, told))?);
    }
    Ok(Beside { _there: there, here })
}

/// The films over the clip `entry` that are here, each with where: every file that is one by its name.
fn films_here(entry: &ClipEntry) -> io::Result<Vec<(FilmId, PathBuf)>> {
    let id_of = |path: &Path| FilmId::of_extension(&path.extension()?.to_string_lossy());
    let films = films::of(&entry.video_path)?.into_iter();
    Ok(films.filter_map(|path| Some((id_of(&path)?, path))).collect())
}

/// The temp name in the folder `dir` of the film `film` over the clip `clip`.
fn staged(dir: &Path, clip: ClipId, film: FilmId) -> PathBuf {
    dir.join(format!(".{clip}.{film}.tmp"))
}

/// Copies the film `here` to its temp name.
fn stage(here: &Path, temp: &Path, told: Told<'_>) -> io::Result<()> {
    write((here, FILM_STEP), temp, told)
}

/// The file at `path`, on its disk and held, once it `is_it`, with what that said; `write` puts it there where
/// it is not. One that was there is read once.
fn settle<T>(
    path: &Path,
    write: impl Fn() -> io::Result<()>,
    is_it: impl Fn(&Path) -> io::Result<Option<T>>,
) -> io::Result<(HeldFile, T)> {
    for is_written in [false, true] {
        if is_written {
            write()?;
        } else if is_free(path)? {
            continue;
        }
        // Nobody may write to it while it is held, and a flush is a write.
        flush_all(&[path])?;
        let held = HeldFile::open(path).map_err(|error| at_path(error, path))?;
        if let Some(own) = is_it(path)? {
            return Ok((held, own));
        }
    }
    Err(unlike(path))
}

/// Whether nothing is at `path` but at most the name taken for it.
fn is_free(path: &Path) -> io::Result<bool> {
    match fs::metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        found => found.map(|own| own.len() == 0).map_err(|error| at_path(error, path)),
    }
}

/// The file `here`, as it was before it was read, when the one at `there` [`is_same`].
fn as_here(
    (here, step): (&Path, usize),
    there: &Path,
    told: Told<'_>,
) -> io::Result<Option<KnownFile>> {
    let source = File::open(here).map_err(|error| at_path(error, here))?;
    let own = KnownFile::of(&source).map_err(|error| at_path(error, here))?;
    Ok(is_same((&source, step), there, told)?.then_some(own))
}

/// Copies `from` into the place of `to` through `temp`, whole or not at all. A whole copy that is at `temp`
/// already is taken.
fn take_the_place(
    (from, step): (&Path, usize),
    temp: &Path,
    to: &Path,
    told: Told<'_>,
) -> io::Result<()> {
    let is_staged = looks(from, temp)?;
    let put = if is_staged { Ok(()) } else { write((from, step), temp, told) }
        .and_then(|()| flush_all(&[temp]))
        .and_then(|()| fs::rename(temp, to).map_err(|error| at_path(error, to)));
    if put.is_err() {
        // Every reader skips the name.
        let _left_behind = fs::remove_file(temp);
    }
    put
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

/// Has the folder put those of `files` on its disk that are there.
fn flush_all(files: &[&Path]) -> io::Result<()> {
    for path in files {
        // Windows flushes a file only through a handle that may write.
        match OpenOptions::new().write(true).open(path) {
            Ok(file) => flush(path, &file).map_err(|error| at_path(error, path))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(at_path(error, path)),
        }
    }
    Ok(())
}

/// [`copy_video`], in pieces of `step`.
fn write((from, step): (&Path, usize), temp: &Path, told: Told<'_>) -> io::Result<()> {
    let mut source = past_the_cache(OpenOptions::new().read(true), from)?;
    let found = source.metadata()?;
    let mut writes = OpenOptions::new();
    let writes = writes.write(true).create(true).truncate(true);
    let mut copy = past_the_cache(writes, temp)?;
    let mut memory = Aligned::default();
    let buffer = memory.whole(step)?;
    let mut gone = 0_u64;
    loop {
        go_on(told, gone)?;
        let read = source.read(buffer)?;
        // Whole sectors; what is behind the video's last byte goes right after.
        copy.write_all(buffer.get(..read.next_multiple_of(SECTOR)).unwrap_or_default())?;
        gone += read as u64;
        if read < step {
            break;
        }
    }
    drop(copy);
    let copy = OpenOptions::new().write(true).open(temp).map_err(|error| at_path(error, temp))?;
    copy.set_len(gone)?;
    copy.set_modified(found.modified()?)?;
    if gone == found.len() && copy.metadata()?.len() == gone { Ok(()) } else { Err(unlike(temp)) }
}

fn past_the_cache(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
    options.custom_flags(PAST_THE_CACHE).open(path).map_err(|error| at_path(error, path))
}

/// A step's bytes from a sector's border on, as a file read or written past the cache wants them.
#[derive(Default)]
struct Aligned(Vec<u8>);

impl Aligned {
    fn whole(&mut self, step: usize) -> io::Result<&mut [u8]> {
        self.0.resize(step + SECTOR, 0);
        let skip = self.0.as_ptr().align_offset(SECTOR);
        self.0.get_mut(skip..skip + step).ok_or_else(|| io::Error::other("no buffer"))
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

/// Whether the file at `copy`, read from its disk, holds what `source` does, compared in pieces of `step`.
fn is_same(
    (mut source, step): (impl io::Read, usize),
    copy: &Path,
    told: Told<'_>,
) -> io::Result<bool> {
    let mut there = past_the_cache(OpenOptions::new().read(true), copy)?;
    let mut memory = Aligned::default();
    let buffer = memory.whole(step)?;
    let mut expected = vec![0_u8; step];
    let mut gone = 0_u64;
    loop {
        go_on(told, gone)?;
        let read = there.read(buffer)?;
        let expected = expected.get_mut(..read).unwrap_or_default();
        match source.read_exact(expected) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
            came => came?,
        }
        if buffer.get(..read) != Some(&*expected) {
            return Ok(false);
        }
        gone += read as u64;
        // An unbuffered read stops short only at the file's end.
        if read < step {
            return Ok(source.read(&mut [0])? == 0);
        }
    }
}

fn go_on(told: Told<'_>, gone: u64) -> io::Result<()> {
    if told(gone) { Ok(()) } else { Err(io::ErrorKind::Interrupted.into()) }
}

fn unlike(path: &Path) -> io::Error {
    let what = "the file is not what was written";
    at_path(io::Error::new(io::ErrorKind::InvalidData, what), path)
}

/// Why the work on a file in the folder ended with `error`.
fn of(error: io::Error) -> CopyError {
    match error.kind() {
        io::ErrorKind::Interrupted => CopyError::Stopped,
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => CopyError::Full,
        _ => CopyError::Failed(error),
    }
}

/// The same for the folder `root`, which may be away (module doc).
fn failed(root: &Path, error: io::Error) -> CopyError {
    match of(error) {
        CopyError::Failed(error) => match reach_folder(root) {
            Err(away) => away,
            Ok(()) => CopyError::Failed(error),
        },
        why => why,
    }
}

#[cfg(test)]
#[path = "folder_measure.rs"]
mod measure;
#[cfg(test)]
#[path = "folder_tests.rs"]
mod tests;
