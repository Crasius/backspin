//! The file a video becomes on its way back ([`Partial`]), and the map of what it holds.
//!
//! It has its whole length from the start and is filled piece by piece in any order; NTFS is told
//! that it is sparse, so a piece far behind the others makes it write no zeros before it. On an SSD
//! the bytes go past the system's cache, so the files a game reads stay there.
//!
//! # The map
//! A download with a map (`super::Bringing::map`) keeps a small file: which object the bytes are of,
//! how it is cut, where the partial file lies, and each piece that is there with its checksum. It
//! names a piece only after the file was flushed to the disk, every [`KEPT`] bytes and at the end,
//! so a crash loses the pieces since then and never leaves one that is named and not there. What it
//! names is read again before it counts ([`Partial::look_again`]). It holds 10,000 pieces at most
//! ([`PartPlan`]).
//!
//! A map that is not of this object, that is older than [`MAX_AGE`] or that is damaged goes with its
//! file, and the download begins anew. A file that another program holds, a virus scanner for example,
//! keeps what came: that try fails, and the next one goes on.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::{FileExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use bsp_i18n::text;
use bsp_model::time::WallTime;
use bsp_store::library::{FileIdentity, wall_time};
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_NO_BUFFERING, FILE_SHARE_DELETE, FILE_SHARE_READ,
};

use super::Bringing;
use crate::CloudCopy;
use crate::journal::MAX_AGE;
use crate::pages::{PAGE, Pages};
use crate::platform::{move_to_free, set_sparse};
use crate::transfer::file::Source;
use crate::transfer::summing::{Sum, Summing};
use crate::transfer::{PartPlan, TransferError};
use crate::verify::bare_etag;

const VERSION: u32 = 1;
/// Bytes after which the map is written (our own); after half of a smaller clip.
const KEPT: u64 = 128 << 20;

/// The map (module doc).
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Map {
    version: u32,
    object: String,
    etag: String,
    size: u64,
    crc64nvme: Option<u64>,
    /// The length of every piece but the last.
    cut: u64,
    /// The partial file.
    file: PathBuf,
    began: WallTime,
    /// The pieces that are there, each with its CRC64NVME. Earlier builds had larger ones, which go on.
    ranges: BTreeMap<u32, u64>,
    /// So many from the first on are known to be there.
    #[serde(skip)]
    in_a_row: u32,
}

impl Map {
    fn load(path: &Path) -> Option<Self> {
        let bytes = fs::read(path).ok()?;
        serde_json::from_slice::<Self>(&bytes).ok().filter(|map| map.version == VERSION)
    }

    fn is_of(&self, copy: &CloudCopy, now: WallTime) -> bool {
        let age = now.as_unix_millis().saturating_sub(self.began.as_unix_millis());
        self.object == copy.object
            && self.etag == bare_etag(&copy.etag)
            && self.size == copy.size.as_bytes()
            && self.crc64nvme == copy.crc64nvme
            && (0..=MAX_AGE.as_millis()).contains(&age)
    }
}

/// The file on its way (module doc).
pub(super) struct Partial {
    path: PathBuf,
    dest: PathBuf,
    file: File,
    is_direct: bool,
    pieces: PartPlan,
    map: Mutex<Map>,
    /// Where the map is kept, and how many pieces the one on the disk names.
    kept: Option<(PathBuf, Mutex<usize>)>,
}

impl Partial {
    /// The file of an earlier try, or a new one that is cut into `pieces`.
    pub(super) fn open(
        bringing: Bringing<'_>,
        pieces: PartPlan,
        now: WallTime,
    ) -> Result<Self, TransferError> {
        let Bringing { copy, dest, map, .. } = bringing;
        if fs::exists(dest).unwrap_or(false) {
            let taken = io::ErrorKind::AlreadyExists.into();
            return Err(TransferError::file(text!("file.place"))(taken));
        }
        if let Some(own) = map.and_then(Map::load) {
            let again = Self::again(&own, bringing, now);
            if let Some(partial) = again.map_err(TransferError::file(text!("file.open")))? {
                return Ok(partial);
            }
            forget(&own.file);
        }
        let path =
            bsp_store::atomic::temp_path(dest).map_err(TransferError::file(text!("file.name")))?;
        if let Some(folder) = dest.parent() {
            fs::create_dir_all(folder).map_err(TransferError::file(text!("file.make_folder")))?;
        }
        let own = Map {
            version: VERSION,
            object: copy.object.clone(),
            etag: bare_etag(&copy.etag),
            size: copy.size.as_bytes(),
            crc64nvme: copy.crc64nvme,
            cut: pieces.part_size().as_bytes(),
            file: path,
            began: now,
            ranges: BTreeMap::new(),
            in_a_row: 0,
        };
        let partial = Self::on(own, (dest, pieces), map, true)
            .map_err(TransferError::file(text!("file.create")))?;
        if let Err(error) = partial.keep(true) {
            partial.ended(false);
            return Err(TransferError::file(text!("file.write_journal"))(error));
        }
        Ok(partial)
    }

    /// The file `own` names, when it is what is brought now; an error when another program holds it.
    fn again(own: &Map, bringing: Bringing<'_>, now: WallTime) -> io::Result<Option<Self>> {
        let Bringing { copy, dest, map, .. } = bringing;
        let pieces = PartPlan::with_part_size(copy.size, own.cut);
        let is_ours = own.is_of(copy, now) && own.file.parent() == dest.parent();
        let Some(pieces) = pieces.filter(|_| is_ours) else { return Ok(None) };
        let partial = match Self::on(own.clone(), (dest, pieces), map, false) {
            Ok(partial) => partial,
            Err(error) if is_held(&error) => return Err(error),
            Err(_) => return Ok(None),
        };
        let len = partial.file.metadata()?.len();
        // One that could not take its place was cut to the video's length before.
        if len == copy.size.as_bytes() {
            partial.file.set_len(partial.room())?;
        }
        Ok([copy.size.as_bytes(), partial.room()].contains(&len).then_some(partial))
    }

    fn on(
        own: Map,
        (dest, pieces): (&Path, PartPlan),
        map: Option<&Path>,
        is_new: bool,
    ) -> io::Result<Self> {
        let page = u64::try_from(PAGE).unwrap_or(1);
        let folder = dest.parent().unwrap_or(dest);
        let is_direct = own.cut.is_multiple_of(page) && bsp_store::is_on_ssd(folder);
        let mut open = OpenOptions::new();
        open.read(true).write(true).create_new(is_new);
        open.share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0);
        if is_direct {
            open.custom_flags(FILE_FLAG_NO_BUFFERING.0);
        }
        let path = own.file.clone();
        let file = open.open(&path)?;
        let count = own.ranges.len();
        let kept = map.map(|map| (map.to_owned(), Mutex::new(count)));
        let map = Mutex::new(own);
        let partial = Self { path, dest: dest.to_owned(), file, is_direct, pieces, map, kept };
        if is_new {
            // A drive that knows no such files writes the zeros.
            if let Err(error) = set_sparse(&partial.file, true) {
                tracing::debug!("The file of a download is not sparse: {error}");
            }
            if let Err(error) = partial.file.set_len(partial.room()) {
                forget(&partial.path);
                return Err(error);
            }
        }
        Ok(partial)
    }

    /// The length of the file on its way: whole pages where it is written past the cache.
    fn room(&self) -> u64 {
        let size = self.pieces.size().as_bytes();
        let page = u64::try_from(PAGE).unwrap_or(1);
        if self.is_direct { size.next_multiple_of(page) } else { size }
    }

    fn map(&self) -> MutexGuard<'_, Map> {
        self.map.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it lies on an SSD, written and read past the system's cache.
    pub(super) const fn is_on_ssd(&self) -> bool {
        self.is_direct
    }

    pub(super) const fn pieces(&self) -> PartPlan {
        self.pieces
    }

    /// The pieces that are not there.
    pub(super) fn missing(&self) -> Vec<u32> {
        let map = self.map();
        (1..=self.pieces.count()).filter(|number| !map.ranges.contains_key(number)).collect()
    }

    /// Bytes of the pieces that are there.
    pub(super) fn bytes(&self) -> u64 {
        self.sums().map(|(_, len)| len).sum()
    }

    /// The checksum and the length of each piece that is there, in order.
    pub(super) fn sums(&self) -> impl Iterator<Item = (Option<u64>, u64)> + use<> {
        let (there, pieces) = (self.map().ranges.clone(), self.pieces);
        there
            .into_iter()
            .map(move |(number, crc)| (Some(crc), pieces.part(number).map_or(0, |piece| piece.len)))
    }

    /// Whether every byte before `end` is there.
    pub(super) fn has_all_before(&self, end: u64) -> bool {
        let last = end.div_ceil(self.pieces.part_size().as_bytes()).max(1);
        let last = u32::try_from(last).unwrap_or(u32::MAX);
        let mut map = self.map();
        while map.in_a_row < last && map.ranges.contains_key(&(map.in_a_row + 1)) {
            map.in_a_row += 1;
        }
        map.in_a_row >= last
    }

    /// The file as something to read, beside what is written.
    pub(super) fn source(&self) -> io::Result<Source> {
        Source::beside(&self.path, self.is_direct)
    }

    /// Reads the pieces that are there and forgets those that are not what came (module doc); how
    /// many. Not every one was read when it `is_over` before.
    pub(super) fn look_again(
        &self,
        is_over: &(dyn Fn() -> bool + Sync),
    ) -> Result<usize, TransferError> {
        let named = self.map().ranges.clone();
        if named.is_empty() {
            return Ok(0);
        }
        let source = self.source().map_err(TransferError::file(text!("file.read")))?;
        let summing =
            Summing { source: &source, plan: self.pieces, is_md5: false, is_crc: true, is_over };
        let numbers: Vec<u32> = named.keys().copied().collect();
        let mut lost = 0;
        summing.run(&numbers, &|_| true, &mut |number, Sum { crc64nvme, .. }| {
            if crc64nvme.as_ref() != named.get(&number) {
                let mut map = self.map();
                map.ranges.remove(&number);
                map.in_a_row = 0;
                lost += 1;
            }
        })?;
        Ok(lost)
    }

    /// The first `len` bytes of `pages` go to `at`: less than whole pages only at the file's end.
    pub(super) fn write(&self, pages: &mut Pages, len: usize, at: u64) -> io::Result<()> {
        let len = if self.is_direct { len.next_multiple_of(PAGE) } else { len };
        let mut written = 0;
        while let Some(rest) = pages.first(len).get(written..).filter(|rest| !rest.is_empty()) {
            let now = self.file.seek_write(rest, at + u64::try_from(written).unwrap_or(0))?;
            if now == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            written += now;
        }
        Ok(())
    }

    /// Piece `number` is there, with this checksum.
    pub(super) fn record(&self, number: u32, crc64nvme: u64) -> io::Result<()> {
        self.map().ranges.insert(number, crc64nvme);
        self.keep(false)
    }

    /// Writes the map when it is due, or when it `is_last` (module doc, The map).
    fn keep(&self, is_last: bool) -> io::Result<()> {
        let Some((path, named)) = &self.kept else { return Ok(()) };
        let mut named = if is_last {
            named.lock().unwrap_or_else(PoisonError::into_inner)
        } else {
            // Another thread writes one; the next piece asks again.
            let Ok(named) = named.try_lock() else { return Ok(()) };
            named
        };
        let map = {
            let map = self.map();
            if !is_last && map.ranges.len() < *named + self.kept_after() {
                return Ok(());
            }
            map.clone()
        };
        #[cfg(any(test, feature = "test-support"))]
        let is_scratch = bsp_model::scratch::is_declared();
        #[cfg(not(any(test, feature = "test-support")))]
        let is_scratch = false;
        if !is_scratch {
            self.file.sync_data()?;
        }
        bsp_store::atomic::write_json(path, &map)?;
        *named = map.ranges.len();
        Ok(())
    }

    /// The pieces that are fetched before the map is written again ([`KEPT`]).
    fn kept_after(&self) -> usize {
        let pieces = u64::from(self.pieces.count());
        let kept = (KEPT / self.pieces.part_size().as_bytes()).min(pieces.div_ceil(2)).max(1);
        usize::try_from(kept).unwrap_or(usize::MAX)
    }

    /// The whole file takes its place, with the time the copy records as far as its drive keeps it. Which
    /// file it is, and that time.
    pub(super) fn place(
        &self,
        copy: &CloudCopy,
    ) -> Result<(FileIdentity, WallTime), TransferError> {
        let millis = u64::try_from(copy.file_modified.as_unix_millis()).unwrap_or(0);
        let modified = UNIX_EPOCH + Duration::from_millis(millis);
        let modified = self
            .file
            .set_len(self.pieces.size().as_bytes())
            .and_then(|()| {
                // Every piece is there, so it is a file like any other.
                if let Err(error) = set_sparse(&self.file, false) {
                    tracing::debug!("The file of a download stays marked as sparse: {error}");
                }
                self.file.set_modified(modified)?;
                self.file.sync_all()?;
                self.file.metadata()?.modified()
            })
            .map_err(TransferError::file(text!("file.finish")))?;
        move_to_free(&self.path, &self.dest).map_err(TransferError::file(text!("file.place")))?;
        self.forget_map();
        let own = FileIdentity::of(&self.file).map_err(TransferError::file(text!("file.place")))?;
        Ok((own, wall_time(modified)))
    }

    /// The download ended without its file; `goes_on` keeps what came for the next try.
    pub(super) fn ended(&self, goes_on: bool) {
        if goes_on && self.kept.is_some() {
            match self.keep(true) {
                Ok(()) => return,
                Err(error) => tracing::warn!("The map of a download was not written: {error}"),
            }
        }
        forget(&self.path);
        self.forget_map();
    }

    fn forget_map(&self) {
        if let Some((path, _)) = &self.kept {
            forget(path);
        }
    }
}

/// Whether a file did not open because another program has it.
pub(super) fn is_held(error: &io::Error) -> bool {
    let code = error.raw_os_error().map(i32::cast_unsigned);
    [ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION].iter().any(|held| code == Some(held.0))
}

/// Removes a file of a download; one that stays is skipped by every reader.
fn forget(path: &Path) {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            tracing::warn!("A file of a download stays behind: {error}");
        }
        _ => {}
    }
}

/// Removes what the download with the map `path` has so far.
pub fn forget_download(path: &Path) {
    if let Some(map) = Map::load(path) {
        forget(&map.file);
    }
    forget(path);
}

/// Removes the maps in `dir` that are too old to go on from, with their files.
pub fn forget_expired_downloads(dir: &Path, now: WallTime) {
    let maps = fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok);
    for path in maps.map(|entry| entry.path()) {
        let Some(map) = Map::load(&path) else { continue };
        if now.as_unix_millis().saturating_sub(map.began.as_unix_millis()) > MAX_AGE.as_millis() {
            forget_download(&path);
        }
    }
}
