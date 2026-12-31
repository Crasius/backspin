//! Bringing a clip's video back to this PC (`docs/architecture.md`, Cloud, The library's view:
//! the user's "bring back to this PC").
//!
//! # In ranges, side by side
//! [`Transfer::download`] reads the copy's object in ranges, as many at once as there are lanes
//! (`super::lanes`), each with the copy's `ETag`, so a replaced object is an error and never a mix
//! of two files. The ranges are cut so that a clip fills every lane (`cut`); the bytes of each go
//! from the line to their place in the file as they come, through one buffer.
//!
//! # The file on the way
//! It lies beside the target path (`partial`) and takes its place only once it is whole and proven,
//! and only where no other file is. Then it gets the modified time the copy records, so the library
//! still sees the video the copy is of (`CloudCopy::matches_video`) and does not upload it again.
//!
//! With a map ([`Bringing::map`]) a download that ended goes on where it was, after a crash of
//! the PC too: the map names a range once its bytes are on the disk, and what it names is read
//! again and held against the checksum it came with before the rest is fetched.
//!
//! # Proof
//! - **A copy with a CRC64NVME** is proven by it: each range is summed as it comes, and the whole
//!   object's follows from them. Then the file is read again and held against the same sums: who asked
//!   for the video may let go of the copy, so what counts is what the disk holds, not what came.
//! - **Any other** by its size and its `ETag`, which follows from the MD5s of the parts it went up in
//!   ([`PartPlan::of_object`]). They are made from the file, eight parts at once, on a thread that
//!   follows the ranges (`bsp-download-sums`).
//!
//! A copy that is not verified has an `ETag` of another kind; its download is checked by size
//! only and reported as [`Downloaded::proven`] `false`.
//!
//! The caller's `told` hears the bytes done of the copy's size on the calling thread: the job's
//! progress for the app.
//!
//! # Memory
//! One buffer of `ROOM` and one connection's for each range on its way, and the sums' (`super::sums`).

mod board;
mod partial;

use std::io;
use std::path::Path;

use bsp_i18n::text;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use bsp_store::library::FileIdentity;

use self::board::Board;
use self::partial::Partial;
pub use self::partial::{forget_download, forget_expired_downloads};
use super::summing::{Sum, Summing};
use super::{Backoff, Lanes, PartPlan, Transfer, TransferError, spawn};
use crate::CloudCopy;
use crate::pages::Pages;
use crate::source::HeldParts;
use crate::target::{ByteRange, ErrorClass, Problem, RemoteRef, Sink, Target, TargetError};
use crate::verify::{
    Crc64Nvme, Md5, Mismatch, bare_etag, crc64_of_parts, expected_etag, is_of_parts,
};

/// Bytes that go to the disk at once (our own): a quarter of it cost a third more CPU beside the line.
pub(super) const ROOM: usize = 1 << 20;
/// The least a range is cut to (our own): below, the round trip of a request costs more than a lane
/// brings.
const LEAST: u64 = 1 << 20;

/// A finished download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Downloaded {
    pub size: ByteSize,
    /// The bytes were checked against the copy (module doc, Proof).
    pub proven: bool,
    /// Which file it became, and its time as the drive keeps it.
    pub file: FileIdentity,
    pub modified: WallTime,
}

/// A video on its way back.
#[derive(Clone, Copy, Debug)]
pub struct Bringing<'a> {
    pub copy: &'a CloudCopy,
    /// Where the video goes; no file may be there.
    pub dest: &'a Path,
    /// Where a download keeps what it has (module doc, The file on the way); `None` for one that
    /// begins anew each time.
    pub map: Option<&'a Path>,
    /// What this PC has of the copy already, from playing it: it is not fetched again.
    pub held: Option<&'a HeldParts>,
}

/// The downloads of a transfer: this module's half of what a [`Transfer`] does.
pub(super) struct Downloading<'t, 'a>(pub(super) &'t Transfer<'a>);

impl<'a> std::ops::Deref for Downloading<'_, 'a> {
    type Target = Transfer<'a>;

    fn deref(&self) -> &Transfer<'a> {
        self.0
    }
}

/// How a file of `size` is fetched on `lanes`: in ranges of a mebibyte's multiple, none longer than
/// `most` and none shorter than [`LEAST`], so that a clip fills every lane.
fn cut(size: ByteSize, lanes: &Lanes, most: u64) -> PartPlan {
    let least = LEAST.min(most);
    let each = size.as_bytes().div_ceil(u64::try_from(lanes.cap()).unwrap_or(1));
    PartPlan::cut(size, each.next_multiple_of(least).clamp(least, most))
}

impl Downloading<'_, '_> {
    /// Downloads a video (module doc). On any failure `dest` is as it was; what came stays only
    /// for a download with a map that may go on. `told` hears how far it is.
    pub(super) fn download(
        &self,
        bringing: Bringing<'_>,
        told: &dyn Fn(u64, u64),
    ) -> Result<Downloaded, TransferError> {
        let copy = bringing.copy;
        let ranges = cut(copy.size, &self.lanes, self.part_size.as_bytes());
        let partial = Partial::open(bringing, ranges, self.pace.clock.wall_now())?;
        let fetched = self.fetch(bringing, &partial, told).and_then(|proven| {
            let (file, modified) = partial.place(copy)?;
            Ok(Downloaded { size: copy.size, proven, file, modified })
        });
        if let Err(error) = &fetched {
            partial.ended(goes_on(error));
        }
        fetched
    }

    /// Fetches what `partial` lacks and holds the whole against the copy; whether it is proven.
    fn fetch(
        &self,
        bringing: Bringing<'_>,
        partial: &Partial,
        told: &dyn Fn(u64, u64),
    ) -> Result<bool, TransferError> {
        let copy = bringing.copy;
        let total = copy.size.as_bytes();
        self.look_again(partial)?;
        let held = partial.bytes();
        if held > 0 {
            tracing::info!("A download goes on with {held} of {total} bytes.");
        }
        self.progress.begin(held, total);
        told(held, total);
        let parts = PartPlan::of_object(copy.size, self.part_size.as_bytes(), &copy.etag);
        let mut md5s = Vec::new();
        let board = Board::new(partial, self.progress);
        std::thread::scope(|scope| {
            let (board, md5s) = (&board, &mut md5s);
            let failed = &|error| board.fail(error);
            // Counted before the sums ask whether anybody still fetches.
            let works: Vec<_> =
                (0..self.lanes.cap().min(board.missing())).map(|_| board.works()).collect();
            if copy.crc64nvme.is_none() {
                let sums = move || {
                    self.lanes.entered();
                    match sums_of(board, parts) {
                        Ok(own) => *md5s = own,
                        Err(error) => board.fail(error),
                    }
                };
                spawn(scope, ("bsp-download-sums", sums), failed);
            }
            for work in works {
                let fetches = move || {
                    self.lanes.entered();
                    self.fetch_ranges(board, bringing);
                    drop(work);
                };
                spawn(scope, ("bsp-download-part", fetches), failed);
            }
            board.watch(&|done| told(done.min(total), total));
        });
        board.ended()?;
        let is_proven = proves(copy, partial, (&md5s, parts))?;
        // The MD5s were made from the file.
        if copy.crc64nvme.is_some() && self.look_again(partial)? > 0 {
            let other = io::ErrorKind::InvalidData.into();
            return Err(TransferError::file(text!("file.write"))(other));
        }
        Ok(is_proven)
    }

    /// Reads what `partial` has and forgets the ranges that are not what came; how many.
    fn look_again(&self, partial: &Partial) -> Result<usize, TransferError> {
        let is_over = || self.pace.wait.stopped();
        let lost = partial.look_again(&is_over)?;
        // Then not every one was read.
        if is_over() { Err(TransferError::Stopped) } else { Ok(lost) }
    }

    /// Fetches one range after another until none is left or the download ended.
    fn fetch_ranges(&self, board: &Board<'_>, bringing: Bringing<'_>) {
        let remote = RemoteRef::of_copy(bringing.copy);
        let from = (self.target, &remote, bringing.held);
        let mut pages = Pages::default();
        while let Some((number, range)) = board.next() {
            let Some(_lane) = self.lanes.take(self.pace.wait, self.first) else {
                return board.fail(TransferError::Stopped);
            };
            let seed = self.pace.clock.now().as_hns().cast_unsigned() ^ u64::from(number);
            let mut backoff = Backoff::new(seed);
            let mut unwritten = None;
            let fetched = self.attempt(&mut backoff, text!("call.read"), || {
                let mut into = Writing::new(board, &mut pages, range);
                let ended = into.fill(from, range).map(|()| into.crc.value());
                if ended.is_err() {
                    board.took_back(into.came);
                }
                unwritten = into.failed;
                ended
            });
            match (fetched, unwritten) {
                (Ok(crc), _) => board.record(number, crc),
                (Err(_), Some(error)) => {
                    return board.fail(TransferError::file(text!("file.write"))(error));
                }
                // The object ends before the copy does.
                (Err(TransferError::Target(error)), _) if error.is(Problem::PastEnd) => {
                    return board.fail(TransferError::WrongCopy(Mismatch::Size));
                }
                (Err(error), None) => return board.fail(error),
            }
        }
    }
}

/// Whether a later try may use what came: the target did not answer or refused the keys, or the
/// download was stopped. A disk that did not take it needs its room back.
fn goes_on(error: &TransferError) -> bool {
    match error {
        TransferError::Target(error) => {
            matches!(error.class(), ErrorClass::Later | ErrorClass::Refused)
        }
        TransferError::Stopped => true,
        _ => false,
    }
}

/// The MD5s of `parts`, each made once the bytes are in the file.
fn sums_of(board: &Board<'_>, parts: PartPlan) -> Result<Vec<Md5>, TransferError> {
    let source = board.source()?;
    let is_over = || board.failed();
    let summing =
        Summing { source: &source, plan: parts, is_md5: true, is_crc: false, is_over: &is_over };
    let mut md5s = Vec::new();
    let numbers: Vec<u32> = (1..=parts.count()).collect();
    summing.run(
        &numbers,
        &|group| {
            let last = group.last().and_then(|last| parts.part(*last));
            last.is_some_and(|last| board.waits_for(last.start + last.len))
        },
        &mut |_, Sum { md5, .. }| md5s.extend(md5),
    )?;
    Ok(md5s)
}

/// Holds what came against the copy (module doc, Proof); whether it is proven.
fn proves(
    copy: &CloudCopy,
    partial: &Partial,
    (md5s, parts): (&[Md5], PartPlan),
) -> Result<bool, TransferError> {
    if let Some(recorded) = copy.crc64nvme {
        if crc64_of_parts(partial.sums()) != Some(recorded) {
            return Err(TransferError::WrongCopy(Mismatch::Checksum));
        }
        // A copy that was not proven when it went up is not proven by what the target says of it.
        return Ok(copy.verified);
    }
    let single = parts.is_single() && !is_of_parts(&copy.etag);
    let proven = expected_etag(md5s, single) == bare_etag(&copy.etag);
    if !proven && copy.verified {
        return Err(TransferError::WrongCopy(Mismatch::Etag));
    }
    Ok(proven)
}

/// A range on its way into the file.
struct Writing<'a, 'b> {
    board: &'a Board<'b>,
    pages: &'a mut Pages,
    /// Where the first byte in `pages` goes, and how many are there.
    at: u64,
    held: usize,
    end: u64,
    crc: Crc64Nvme,
    came: u64,
    failed: Option<io::Error>,
}

impl<'a, 'b> Writing<'a, 'b> {
    fn new(board: &'a Board<'b>, pages: &'a mut Pages, range: ByteRange) -> Self {
        let (at, end) = (range.start, range.start + range.len);
        Self { board, pages, at, held: 0, end, crc: Crc64Nvme::new(), came: 0, failed: None }
    }

    /// Fetches the whole `range`; a target may hand on less at once than it was asked for.
    /// What is `held` is not asked for.
    fn fill(
        &mut self,
        (target, remote, held): (&dyn Target, &RemoteRef, Option<&HeldParts>),
        range: ByteRange,
    ) -> Result<(), TargetError> {
        while self.came < range.len {
            let mut rest = range.from(self.came);
            match held.map(|held| held.give(rest, self)) {
                Some(Ok(_)) if self.failed.is_some() => {
                    return Err(TargetError::stopped(text!("call.read")));
                }
                Some(Ok(_)) => continue,
                // Some may have come before the file did not read on.
                Some(Err(missing)) => {
                    rest = range.from(self.came);
                    rest.len = missing.min(rest.len);
                }
                None => {}
            }
            if target.fetch(remote, rest, self)? == 0 {
                let what = text!("copy.ends_early");
                return Err(TargetError::new(Problem::PastEnd, what));
            }
        }
        Ok(())
    }
}

impl Sink for Writing<'_, '_> {
    fn room(&mut self) -> &mut [u8] {
        let left = usize::try_from(self.end - self.at).unwrap_or(usize::MAX).min(ROOM);
        self.pages.of(ROOM).get_mut(self.held..left).unwrap_or_default()
    }

    fn came(&mut self, count: usize) -> io::Result<()> {
        let there = self.pages.first(self.held + count);
        self.crc.update(there.get(self.held..).unwrap_or_default());
        self.held += count;
        let bytes = u64::try_from(count).unwrap_or(0);
        self.came += bytes;
        self.board.came(bytes);
        let held = u64::try_from(self.held).unwrap_or(0);
        if self.held < ROOM && self.at + held < self.end {
            return Ok(());
        }
        let written = self.board.write(self.pages, self.held, self.at);
        self.at += held;
        self.held = 0;
        written.map_err(|error| {
            let kind = error.kind();
            self.failed = Some(error);
            kind.into()
        })
    }
}

#[cfg(test)]
mod tests;
