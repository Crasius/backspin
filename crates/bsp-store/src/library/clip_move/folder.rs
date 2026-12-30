//! A clip copied into a folder outside the library (a disk, a USB drive, a NAS): the video, the
//! sidecar, the picture and the recorded input, in the layout and with the names a clips folder has
//! (`<folder>\<game>\<clip>.mp4`), so the folder can be opened as one later.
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
//! - **There already** ([`find_in_folder`]): the clip's own sidecar with a video of the same length
//!   and time. The time tells it from a copy another program did not finish, and may be
//!   `TIME_SLACK_MS` off, since a FAT drive keeps two seconds. It is what the user is told.
//! - **Proven** ([`prove_in_folder`]) before anything is deleted because of a copy that was there before: a
//!   video of the clip's length is held and the caller holds its bytes against what it knows of them. What
//!   belongs to the clip is made complete, and all of it is flushed under its names.
//! - **Brought up to date** ([`complete_in_folder`]) before the copy it came from goes and before the clip
//!   leaves the library: the user may have tagged it since the proof. What lies beside the video goes there in
//!   small pieces, however long an input track is, and is read back from the folder's disk and held as the
//!   video is.
//! - **The folder that is away** ([`CopyError::Away`]) is told from a clip that does not go: the
//!   folder itself is never created.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use serde::Deserialize;

use crate::library::input::input_path;
use crate::library::picture::picture_path;
use crate::library::{ClipEntry, HeldFile, wall_time};
use crate::paths::game_folder_name;
use crate::{at_path, atomic};

/// Bytes of a video moved per call: a stop is taken between two calls (our own).
const STEP: usize = 1 << 22;
/// The same for what lies beside it, which is short (our own).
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

/// Hears how many bytes went; `false` stops the work.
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
/// `proves` says whether that is the clip's video; if not, nothing stays. The video under its name, held.
pub fn put_in_folder<E: From<CopyError>>(
    root: &Path,
    (entry, sidecar, own): (&ClipEntry, &Sidecar, &str),
    write: impl FnOnce(&Path) -> Result<(), E>,
    proves: impl FnOnce(&Path) -> Result<bool, E>,
) -> Result<Option<HeldFile>, E> {
    reach_folder(root)?;
    let failed = |error| E::from(failed(root, error));
    let dir = root.join(game_folder_name(&entry.sidecar.game));
    fs::create_dir_all(&dir).map_err(|error| failed(at_path(error, &dir)))?;
    // Every reader skips the name.
    let temp = dir.join(format!(".{}.{own}.tmp", entry.id));
    // What an earlier try left is not known to be whole.
    let _absent = fs::remove_file(&temp);
    let put = write(&temp).and_then(|()| {
        let mut held = hold(&temp).map_err(failed)?;
        if !proves(&temp)? {
            return Ok(None);
        }
        place(root, (entry, sidecar), &mut held).map_err(failed)?;
        Ok(Some(held))
    });
    if !matches!(put, Ok(Some(_))) {
        let _left_behind = fs::remove_file(&temp);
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
            drop(settle_beside(&video, entry, sidecar).map_err(failed)?);
            return Ok(Some(held));
        }
    }
    Ok(None)
}

/// Writes `sidecar` and what else belongs to the clip `entry` beside its `video` in the folder `root` as
/// it is here now; those files, held (module doc).
pub fn complete_in_folder(
    root: &Path,
    (entry, sidecar): (&ClipEntry, &Sidecar),
    video: &Path,
) -> Result<Vec<HeldFile>, CopyError> {
    settle_beside(video, entry, sidecar).map_err(|error| failed(root, error))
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
    let is_taken = video.exists() || sidecar.exists() || beside.iter().any(|path| path.exists());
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
        drop(settle_beside(&video, entry, sidecar)?);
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
/// clip's: `sidecar`, the picture and the input track it has here. Each is on the folder's disk then and held.
fn settle_beside(video: &Path, entry: &ClipEntry, sidecar: &Sidecar) -> io::Result<Vec<HeldFile>> {
    let (path, json) = (video.with_extension("json"), serde_json::to_vec_pretty(sidecar)?);
    let writes = || atomic::write(&path, &json);
    let mut held = vec![settle(&path, writes, |path| {
        is_same((json.as_slice(), SMALL_STEP), path, &|_gone| true)
    })?];
    for beside in [picture_path, input_path] {
        let (here, there) = (beside(&entry.video_path), beside(video));
        if !fs::exists(&here).map_err(|error| at_path(error, &here))? {
            continue;
        }
        held.push(settle(
            &there,
            || take_the_place(&here, &there),
            |there| {
                let here = File::open(&here).map_err(|error| at_path(error, &here))?;
                is_same((&here, SMALL_STEP), there, &|_gone| true)
            },
        )?);
    }
    Ok(held)
}

/// The file at `path`, on its disk and held, once it `is_it`; `write` puts it there where it is not.
fn settle(
    path: &Path,
    write: impl Fn() -> io::Result<()>,
    is_it: impl Fn(&Path) -> io::Result<bool>,
) -> io::Result<HeldFile> {
    let is_there = fs::exists(path).map_err(|error| at_path(error, path))?;
    if !is_there || !is_it(path)? {
        write()?;
    }
    // Nobody may write to it while it is held, and a flush is a write.
    flush_all(&[path])?;
    let held = HeldFile::open(path).map_err(|error| at_path(error, path))?;
    if is_it(path)? { Ok(held) } else { Err(unlike(path)) }
}

/// Copies `from` into the place of `to`, whole or not at all.
fn take_the_place(from: &Path, to: &Path) -> io::Result<()> {
    let temp = atomic::temp_path(to)?;
    let put = write((from, SMALL_STEP), &temp, &|_gone| true)
        .and_then(|()| flush_all(&[&temp]))
        .and_then(|()| fs::rename(&temp, to).map_err(|error| at_path(error, to)));
    if put.is_err() {
        // Every reader skips the name.
        let _left_behind = fs::remove_file(&temp);
    }
    put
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
