//! The file work of a share target (`super`, module doc): pieces written at their place, a file
//! read back past Windows' cache, the temp names of unfinished copies.

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bsp_model::time::{Clock as _, QpcClock, WallTime};
use bsp_store::library::FileIdentity;

use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_NO_BUFFERING, FILE_FLAG_SEQUENTIAL_SCAN, FILE_FLAG_WRITE_THROUGH,
};

use crate::limit::Limit;
use crate::pages::{PAGE, Pages};
use crate::verify::{Crc64Nvme, Md5, PartHasher};

/// Bytes moved per call (our own): small enough that a hang-up ends a call within one such
/// step, large enough that a LAN copy is not held up by calls.
pub(super) const STEP: usize = 1 << 20;
/// The same when a file is read back (our own): Windows asks a share for the pieces of it side by
/// side, so the round trip of a step counts for little.
const FAR_STEP: usize = 4 << 20;
/// What an unfinished copy's temp name ends in, before its upload id (module doc of `super`).
pub(super) const PART_MARK: &str = ".bsppart";

/// How the bytes of a call go: in steps, each paid for (`crate::limit`), what
/// is written before and what is read after it, until the target hangs up.
pub(super) struct Going<'a> {
    pub(super) limit: &'a Limit,
    pub(super) is_hung_up: &'a dyn Fn() -> bool,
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

/// The temp file of the upload `id` of `path`; `None` is a copy in one piece.
pub(super) fn temp_of(path: &Path, id: Option<&str>) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(PART_MARK);
    if let Some(id) = id {
        name.push("-");
        name.push(id);
    }
    PathBuf::from(name)
}

/// A new upload id: the time, the process and a count, so two programs and two calls never
/// meet (our own).
pub(super) fn new_id() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let millis = QpcClock.wall_now().as_unix_millis();
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    format!("{:x}{:x}{count:x}", millis & 0xff_ffff_ffff, std::process::id())
}

/// Opens a temp file for a piece's write: past this PC's cache when it `is_direct`, else written
/// through it. Either way a step that was written is at the share, so a line that breaks fails the
/// step and not a file that looks whole.
pub(super) fn open_for_piece(path: &Path, is_fresh: bool, is_direct: bool) -> io::Result<File> {
    let past = if is_direct { FILE_FLAG_NO_BUFFERING } else { FILE_FLAG_WRITE_THROUGH };
    OpenOptions::new().write(true).create(true).truncate(is_fresh).custom_flags(past.0).open(path)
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
/// page, and has the share put them on its disk; the bytes it holds.
pub(super) fn finish(path: &Path, len: u64) -> io::Result<u64> {
    let file = OpenOptions::new().write(true).open(path)?;
    let held = file.metadata()?.len();
    if held < len || held > len.next_multiple_of(PAGE as u64) {
        return Ok(held);
    }
    if held > len {
        file.set_len(len)?;
    }
    file.sync_all()?;
    Ok(len)
}

/// What a file holds, read back.
pub(super) struct ReadBack {
    pub(super) size: u64,
    /// The MD5 of each part of the cut, in order, when they were asked for.
    pub(super) parts: Vec<Md5>,
    pub(super) crc64nvme: u64,
}

/// Reads `path` back from its disk, past Windows' cache (`FILE_FLAG_NO_BUFFERING`), and sums it up
/// whole, and with a `cut` in parts of that length (the last one shorter).
pub(super) fn read_back(path: &Path, cut: Option<u64>, going: &Going<'_>) -> io::Result<ReadBack> {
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

/// The temp files of unfinished copies with an upload id in `folder`: each one's place (the
/// name without its temp end), id and last write.
pub(super) fn unfinished_in(folder: &Path) -> io::Result<Vec<(PathBuf, String, Option<WallTime>)>> {
    let mut found = Vec::new();
    let mark = format!("{PART_MARK}-");
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some((place, id)) = name.rsplit_once(&mark) else { continue };
        if !place.is_empty() && !id.is_empty() && entry.file_type()?.is_file() {
            let written = entry.metadata().and_then(|meta| meta.modified()).ok();
            let written = written.map(bsp_store::library::wall_time);
            found.push((folder.join(place), id.to_owned(), written));
        }
    }
    Ok(found)
}
