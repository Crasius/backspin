//! The file work of a share target (`super`, module doc): pieces written at their place, a file
//! read back past Windows' cache, the temp names of unfinished copies.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bsp_model::time::{Clock as _, QpcClock, WallTime};

use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_NO_BUFFERING, FILE_FLAG_SEQUENTIAL_SCAN, FILE_FLAG_WRITE_THROUGH,
};

use crate::limit::Limit;
use crate::verify::{Crc64Nvme, Md5, PartHasher};

/// Bytes moved per call (our own): small enough that a hang-up ends a call within one such
/// step, large enough that a LAN copy is not held up by calls.
pub(super) const STEP: usize = 1 << 20;
/// The alignment an unbuffered read needs of its buffer, its length and its offset: a sector,
/// which is at most 4 KiB on the disks Windows serves \[docs: File Buffering\].
const SECTOR: usize = 4096;
/// What an unfinished copy's temp name ends in, before its upload id (module doc of `super`).
pub(super) const PART_MARK: &str = ".bsppart";

/// How the bytes of a call go: in steps, each paid for (`crate::limit`), what
/// is written before and what is read after it, until the target hangs up.
pub(super) struct Going<'a> {
    pub(super) limit: &'a Limit,
    pub(super) is_hung_up: &'a dyn Fn() -> bool,
}

impl Going<'_> {
    /// Bytes of a step at most, whole sectors.
    fn step(&self) -> usize {
        let step = self.limit.at_once().clamp(SECTOR, STEP);
        step - step % SECTOR
    }

    /// Lets `bytes` go; an [`io::ErrorKind::Interrupted`] once the target hung up.
    fn pays(&self, bytes: usize) -> io::Result<()> {
        if self.limit.pay(bytes, self.is_hung_up) && !(self.is_hung_up)() {
            return Ok(());
        }
        Err(io::Error::new(io::ErrorKind::Interrupted, "the target hung up"))
    }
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

/// Opens a temp file for a piece's write: written through, so a written step is on the share
/// and not in this PC's cache (module doc of `super`, Proof).
pub(super) fn open_for_piece(path: &Path, fresh: bool) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(fresh)
        .custom_flags(FILE_FLAG_WRITE_THROUGH.0)
        .open(path)
}

/// Writes what `body` gives, `len` bytes, at `offset` of `file`, step by step, and returns
/// their MD5 and CRC64NVME. Fewer bytes than `len` are an `UnexpectedEof`.
pub(super) fn write_piece(
    file: &mut File,
    offset: u64,
    len: u64,
    body: &mut dyn Read,
    going: &Going<'_>,
) -> io::Result<(Md5, u64)> {
    file.seek(SeekFrom::Start(offset))?;
    let mut hasher = PartHasher::new();
    let mut crc = Crc64Nvme::new();
    let mut buffer = vec![0_u8; STEP];
    let mut left = len;
    while left > 0 {
        let want = usize::try_from(left).unwrap_or(STEP).min(going.step());
        going.pays(want)?;
        let chunk = buffer.get_mut(..want).unwrap_or_default();
        body.read_exact(chunk)?;
        hasher.update(chunk);
        crc.update(chunk);
        file.write_all(chunk)?;
        left -= want as u64;
    }
    file.sync_data()?;
    Ok((hasher.finish(), crc.value()))
}

/// What a file holds, read back.
pub(super) struct ReadBack {
    pub(super) size: u64,
    /// The MD5 of each part of the cut, in order.
    pub(super) parts: Vec<Md5>,
    pub(super) crc64nvme: u64,
}

/// Reads `path` back from its disk, past Windows' cache (`FILE_FLAG_NO_BUFFERING`), hashing
/// it in parts of `part_size` (the last one shorter) and whole.
pub(super) fn read_back(path: &Path, part_size: u64, going: &Going<'_>) -> io::Result<ReadBack> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_NO_BUFFERING.0 | FILE_FLAG_SEQUENTIAL_SCAN.0)
        .open(path)?;
    let mut raw = vec![0_u8; STEP + SECTOR];
    let skip = raw.as_ptr().align_offset(SECTOR);
    let buffer = raw.get_mut(skip..skip + STEP).ok_or_else(|| io::Error::other("no buffer"))?;
    let part_size = part_size.max(1);
    let (mut parts, mut hasher, mut in_part) = (Vec::new(), PartHasher::new(), 0_u64);
    let (mut crc, mut size) = (Crc64Nvme::new(), 0_u64);
    loop {
        let step = going.step();
        let read = file.read(buffer.get_mut(..step).unwrap_or_default())?;
        going.pays(read)?;
        let mut rest = buffer.get(..read).unwrap_or_default();
        crc.update(rest);
        size += read as u64;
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
    if in_part > 0 || parts.is_empty() {
        parts.push(hasher.finish());
    }
    let on_disk = file.metadata()?.len();
    if size != on_disk {
        return Err(io::Error::other(format!("read {size} of the file's {on_disk} bytes")));
    }
    Ok(ReadBack { size, parts, crc64nvme: crc.value() })
}

/// The MD5 of the `len` bytes of `path` from `offset`, read through Windows' cache; `None` when the
/// file ends before them.
pub(super) fn md5_of_range(
    path: &Path,
    (offset, len): (u64, u64),
    going: &Going<'_>,
) -> io::Result<Option<Md5>> {
    let file = File::open(path)?;
    if offset.saturating_add(len) > file.metadata()?.len() {
        return Ok(None);
    }
    let mut hasher = PartHasher::new();
    let mut buffer = vec![0_u8; STEP];
    let (mut at, end) = (offset, offset + len);
    while at < end {
        let want = usize::try_from(end - at).unwrap_or(STEP).min(going.step());
        let chunk = buffer.get_mut(..want).unwrap_or_default();
        let read = file.seek_read(chunk, at)?;
        going.pays(read)?;
        if read == 0 {
            return Ok(None);
        }
        hasher.update(chunk.get(..read).unwrap_or_default());
        at += read as u64;
    }
    Ok(Some(hasher.finish()))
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
        let step = going.step().min(into.len() - filled);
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
