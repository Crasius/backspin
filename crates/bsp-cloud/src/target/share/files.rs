//! The file work of a share target (`super`, module doc): pieces written at their place, a file
//! read back past Windows' cache.

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::{FileExt, MetadataExt as _, OpenOptionsExt};
use std::path::Path;

use bsp_model::ids::ClipId;
use bsp_store::library::{FileIdentity, HeldFile, wall_time};
use serde::Deserialize;

use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_SPARSE_FILE, FILE_FLAG_NO_BUFFERING, FILE_FLAG_SEQUENTIAL_SCAN,
    FILE_FLAG_WRITE_THROUGH,
};

use super::unfinished;
use crate::limit::Limit;
use crate::pages::{PAGE, Pages};
use crate::platform::set_sparse;
use crate::target::Recorded;
use crate::target::word::Word;
use crate::verify::{Crc64Nvme, Md5, PartHasher};

/// Bytes moved per call (our own): small enough that a hang-up ends a call within one such
/// step, large enough that a LAN copy is not held up by calls.
pub(super) const STEP: usize = 1 << 20;
/// The same when a file is read back (our own): Windows asks a share for the pieces of it side by
/// side, so the round trip of a step counts for little.
const FAR_STEP: usize = 4 << 20;

/// Whose clip a sidecar is.
#[derive(Deserialize)]
pub(super) struct Named {
    pub(super) id: ClipId,
}

/// How the bytes of a call go: in steps, each paid for (`crate::limit`), what
/// is written before and what is read after it, until the target hangs up.
pub(crate) struct Going<'a> {
    pub(crate) limit: &'a Limit,
    pub(crate) is_hung_up: &'a dyn Fn() -> bool,
}

impl Going<'_> {
    /// Bytes of a step at most, whole pages.
    fn step(&self, most: usize) -> usize {
        let step = self.limit.at_once().clamp(PAGE, most);
        step - step % PAGE
    }

    /// Lets `bytes` go; an [`io::ErrorKind::Interrupted`] once the target hung up.
    fn pays(&self, bytes: usize) -> io::Result<()> {
        if self.limit.pay(bytes, self.is_hung_up) && !(self.is_hung_up)() {
            return Ok(());
        }
        Err(io::Error::new(io::ErrorKind::Interrupted, "the target hung up"))
    }
}

/// Which file the open `file` is and when it was changed last, to know it by later: whoever writes to
/// it, or puts another one in its place, changes this. `None` where the file system numbers no files
/// for good or does not say when one was changed.
pub(super) fn version_of(file: &File) -> Option<String> {
    let Ok(FileIdentity::Number { volume, number }) = FileIdentity::of(file) else { return None };
    let (written, changed) = crate::platform::changed(file).ok()?;
    (changed != 0).then(|| format!("{volume:x}-{number:x}-{written:x}-{changed:x}"))
}

/// Whether the open `file` is the one that was recorded as `own`, changed since or not. A record without
/// a version names no file.
pub(super) fn is_of(file: &File, own: &Recorded) -> bool {
    let which = |version: &String| version.rsplitn(3, '-').nth(2).map(str::to_owned);
    let (own, now) = (own.stat.version.as_ref(), version_of(file));
    let own = own.and_then(which);
    own.is_some() && own == now.as_ref().and_then(which)
}

/// The names in `folder` in small letters, without the temp files of unfinished copies.
pub(super) fn names_in(folder: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if unfinished::of(&name).is_none() {
            names.push(name.to_lowercase());
        }
    }
    Ok(names)
}

/// The files right in `folder` whose names begin with `start`, each with when it was written by the clock
/// of the computer it lies on.
pub(super) fn words_in(folder: &Path, start: &str) -> io::Result<Vec<Word>> {
    let mut words = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(start) && unfinished::of(&name).is_none() {
            // The folder's own list may be behind for a file that was just written.
            let written = wall_time(std::fs::metadata(entry.path())?.modified()?);
            words.push(Word { object: name.clone(), name, written });
        }
    }
    Ok(words)
}

/// Opens a temp file for a piece's write: past this PC's cache when it `is_direct`, else written
/// through it. Either way a step that was written is at the share, so a line that breaks fails the
/// step and not a file that looks whole.
pub(super) fn open_for_piece(path: &Path, is_fresh: bool, is_direct: bool) -> io::Result<File> {
    let past = if is_direct { FILE_FLAG_NO_BUFFERING } else { FILE_FLAG_WRITE_THROUGH };
    OpenOptions::new().write(true).create(true).truncate(is_fresh).custom_flags(past.0).open(path)
}

/// Lets the pieces of the fresh `file` come in any order. One far behind the others makes the drive write
/// zeros up to it, and the others wait for them \[measured: `share_measure`\]. A sparse file has a gap there
/// until it is whole ([`finish`]). A drive that knows no such files writes the zeros.
///
/// NTFS puts what goes into a gap wherever there is room, so the whole file lies on the drive in about one
/// piece for each [`STEP`], also when its room was reserved before \[measured: 1,700 pieces instead of 50 for
/// 1.8 GB\]. An SSD reads it as fast as one in few pieces \[measured\].
pub(super) fn takes_any_order(file: &File) {
    if let Err(error) = set_sparse(file, true) {
        tracing::debug!("The file of a copy to a folder is not sparse: {error}");
    }
}

/// Whether pieces cut every `cut` bytes begin at a page's border each.
pub(super) const fn is_in_pages(cut: u64) -> bool {
    cut.is_multiple_of(PAGE as u64)
}

/// Writes what `body` gives, `len` bytes, at `offset` of `file`, step by step, and returns their
/// CRC64NVME. Fewer bytes than `len` are an `UnexpectedEof`. A file that `is_direct` gets whole pages:
/// what is behind its last byte goes when it is finished ([`finish`]).
pub(super) fn write_piece(
    (file, is_direct): (&File, bool),
    offset: u64,
    len: u64,
    body: &mut dyn Read,
    going: &Going<'_>,
) -> io::Result<u64> {
    let mut crc = Crc64Nvme::new();
    let mut pages = Pages::default();
    let mut done = 0;
    while done < len {
        let want = usize::try_from(len - done).unwrap_or(STEP).min(going.step(STEP));
        going.pays(want)?;
        let whole = if is_direct { want.next_multiple_of(PAGE) } else { want };
        let bytes = pages.of(whole);
        let own = bytes.get_mut(..want).unwrap_or_default();
        body.read_exact(own)?;
        crc.update(own);
        let mut written = 0;
        while let Some(rest) = bytes.get(written..).filter(|rest| !rest.is_empty()) {
            let now = file.seek_write(rest, offset + done + written as u64)?;
            if now == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            written += now;
        }
        done += want as u64;
    }
    Ok(crc.value())
}

/// Makes the temp file at `path` the `len` bytes that were written, without the rest of the last
/// page, has the share put them on its disk and goes on holding it. One of another length stays as it
/// is: its length.
pub(super) fn finish(path: &Path, len: u64) -> io::Result<Result<HeldFile, u64>> {
    let own = HeldFile::open_to_write(path, &mut OpenOptions::new())?;
    let now = own.file().metadata()?;
    let there = now.len();
    if there < len || there > len.next_multiple_of(PAGE as u64) {
        return Ok(Err(there));
    }
    if there > len {
        own.file().set_len(len)?;
    }
    // Every piece is there, so it is a file like any other.
    if now.file_attributes() & FILE_ATTRIBUTE_SPARSE_FILE.0 != 0
        && let Err(error) = set_sparse(own.file(), false)
    {
        tracing::debug!("The file of a copy to a folder stays marked as sparse: {error}");
    }
    own.file().sync_all()?;
    Ok(Ok(own))
}

/// What a file holds, read back.
pub(crate) struct ReadBack {
    pub(crate) size: u64,
    /// The MD5 of each part of the cut, in order, when they were asked for.
    pub(crate) parts: Vec<Md5>,
    pub(crate) crc64nvme: u64,
}

/// Reads `path` back from its disk, past Windows' cache (`FILE_FLAG_NO_BUFFERING`), and sums it up
/// whole, and with a `cut` in parts of that length (the last one shorter).
pub(crate) fn read_back(path: &Path, cut: Option<u64>, going: &Going<'_>) -> io::Result<ReadBack> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_NO_BUFFERING.0 | FILE_FLAG_SEQUENTIAL_SCAN.0)
        .open(path)?;
    let mut pages = Pages::default();
    let part_size = cut.unwrap_or(1).max(1);
    let (mut parts, mut hasher, mut in_part) = (Vec::new(), PartHasher::new(), 0_u64);
    let (mut crc, mut size) = (Crc64Nvme::new(), 0_u64);
    loop {
        let step = going.step(FAR_STEP);
        let read = file.read(pages.of(step))?;
        going.pays(read)?;
        crc.update(pages.first(read));
        size += read as u64;
        let mut rest = if cut.is_some() { pages.first(read) } else { &[] };
        while !rest.is_empty() {
            let room = usize::try_from(part_size - in_part).unwrap_or(usize::MAX);
            let (now, later) = rest.split_at(room.min(rest.len()));
            hasher.update(now);
            in_part += now.len() as u64;
            if in_part == part_size {
                parts.push(std::mem::replace(&mut hasher, PartHasher::new()).finish());
                in_part = 0;
            }
            rest = later;
        }
        // An unbuffered read stops short only at the file's end; the next one would start off
        // a sector's edge.
        if read < step {
            break;
        }
    }
    if in_part > 0 || (cut.is_some() && parts.is_empty()) {
        parts.push(hasher.finish());
    }
    let on_disk = file.metadata()?.len();
    if size != on_disk {
        return Err(io::Error::other(format!("read {size} of the file's {on_disk} bytes")));
    }
    Ok(ReadBack { size, parts, crc64nvme: crc.value() })
}

/// The CRC64NVME of the `len` bytes of `path` from `offset`, read through Windows' cache; `None` when
/// the file ends before them.
pub(super) fn crc_of_range(
    path: &Path,
    (offset, len): (u64, u64),
    going: &Going<'_>,
) -> io::Result<Option<u64>> {
    let file = File::open(path)?;
    if offset.saturating_add(len) > file.metadata()?.len() {
        return Ok(None);
    }
    let mut crc = Crc64Nvme::new();
    let mut buffer = vec![0_u8; STEP];
    let (mut at, end) = (offset, offset + len);
    while at < end {
        let want = usize::try_from(end - at).unwrap_or(STEP).min(going.step(STEP));
        let chunk = buffer.get_mut(..want).unwrap_or_default();
        let read = file.seek_read(chunk, at)?;
        going.pays(read)?;
        if read == 0 {
            return Ok(None);
        }
        crc.update(chunk.get(..read).unwrap_or_default());
        at += read as u64;
    }
    Ok(Some(crc.value()))
}

/// Reads up to `into.len()` bytes of `path` from `offset`; fewer only at the file's end.
pub(super) fn read_at(
    file: &File,
    offset: u64,
    into: &mut [u8],
    going: &Going<'_>,
) -> io::Result<usize> {
    let mut filled = 0;
    while filled < into.len() {
        let step = going.step(STEP).min(into.len() - filled);
        let rest = into.get_mut(filled..filled + step).unwrap_or_default();
        let read = file.seek_read(rest, offset + filled as u64)?;
        going.pays(read)?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    Ok(filled)
}
