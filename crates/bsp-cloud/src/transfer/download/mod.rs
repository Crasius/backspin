//! Bringing a clip's video back to this PC (`docs/architecture.md`, Cloud, The library's view:
//! the user's "bring back to this PC").
//!
//! # Side by side
//! The file is cut into pieces of a mebibyte (`PIECE`). [`Transfer::download`] reads the copy's object
//! over as many connections at once as there are lanes (`super::lanes`), each a run of pieces in one call
//! and with the copy's `ETag`, so a replaced object is an error and never a mix of two files. The runs are
//! cut so that a clip fills every lane; a connection that is done takes the end of a run that is far
//! behind (`share`). The bytes go from the line to their place in the file as they come, through one
//! buffer. After a failure a run goes on where it was.
//!
//! # Threads
//! A clip has a thread for each run that is on its way, which holds the lane, and one more that waits for the
//! next lane as long as there are runs nobody fetches. So of a hundred clips that come at once there are as
//! many threads and buffers as there are lanes, and one thread more for each clip. One without a checksum has
//! threads for its sums besides (Proof): four at most when it comes by itself, one in a move of many
//! ([`Transfer::asks_freely`]).
//!
//! # The file on the way
//! It lies beside the target path (`partial`) and takes its place only once it is whole and proven,
//! and only where no other file is. Then it gets the modified time the copy records, so the library
//! still sees the video the copy is of (`CloudCopy::matches_video`) and does not upload it again.
//!
//! With a map ([`Bringing::map`]) a download that ended goes on where it was, after a crash of
//! the PC too: the map names a piece once its bytes are on the disk, and what it names is read
//! again and held against the checksum it came with before the rest is fetched.
//!
//! # Proof
//! - **A copy with a CRC64NVME** is proven by it: each piece is summed as it comes, and the whole
//!   object's follows from them. Then the file is read again and held against the same sums: who asked
//!   for the video may let go of the copy, so what counts is what the disk holds, not what came.
//! - **Any other** by its size and its `ETag`, which follows from the MD5s of the parts it went up in
//!   ([`PartPlan::of_object`]). They are made from the file, eight parts at once, on threads that
//!   follow the pieces (`bsp-download-sums`). The runs of a clip that has as many as there are lanes all
//!   end with it, and what they brought is summed only then. So of one that comes by itself to an SSD four
//!   such groups are read side by side; a hard disk's head would go to and fro between them, and of many
//!   clips the others are summed up meanwhile.
//!
//! A copy that is not verified has an `ETag` of another kind; its download is checked by size
//! only and reported as [`Downloaded::proven`] `false`.
//!
//! The caller's `told` hears the bytes done of the copy's size on the calling thread: the job's
//! progress for the app.
//!
//! # Memory
//! One buffer of `ROOM` and one connection's for each run on its way, and the sums' (`super::summing`): a block
//! for each of up to eight parts in each group, 2 MiB from an SSD.

mod board;
mod partial;
mod share;

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::Scope;

use bsp_i18n::text;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use bsp_store::library::FileIdentity;

use self::board::{Board, Worker};
use self::partial::{Partial, is_held};
pub use self::partial::{forget_download, forget_expired_downloads};
use super::summing::{Sum, Summing};
use super::{Backoff, Lane, PartPlan, Transfer, TransferError, spawn};
use crate::CloudCopy;
use crate::pace::stopped_error;
use crate::pages::Pages;
use crate::source::HeldParts;
use crate::sums::AT_ONCE;
use crate::target::{ByteRange, Cut, ErrorClass, Problem, RemoteRef, Sink, Target, TargetError};
use crate::verify::{
    Crc64Nvme, Md5, Mismatch, bare_etag, crc64_of_parts, expected_etag, is_of_parts,
};

/// Bytes that go to the disk at once (our own): a quarter of it cost a third more CPU beside the line.
pub(super) const ROOM: usize = 1 << 20;
/// What a file is cut into (our own): the least a connection is asked for, because the round trip of a
/// request costs more below. Larger for a file that would have more than 10,000 ([`PartPlan`]).
const PIECE: u64 = 1 << 20;
/// Groups of parts that are summed at once from an SSD (module doc, Proof; our own): one thread went on for
/// 0.3 to 0.4 s after a clip of 400 MB had come in 1.3 s \[measured over a line of 2.5 Gbit/s made on one PC, no
/// real storage\].
const SUMMING: usize = 4;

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

impl Downloading<'_, '_> {
    /// Downloads a video (module doc). On any failure `dest` is as it was; what came stays only
    /// for a download with a map that may go on. `told` hears how far it is.
    pub(super) fn download(
        &self,
        bringing: Bringing<'_>,
        told: &dyn Fn(u64, u64),
    ) -> Result<Downloaded, TransferError> {
        let copy = bringing.copy;
        let pieces = PartPlan::cut(copy.size, PIECE.min(self.part_size.as_bytes()));
        let partial = Partial::open(bringing, pieces, self.pace.clock.wall_now())?;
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
        let md5s = Mutex::default();
        let runs = (self.lanes.cap(), self.part_size.as_bytes());
        let board = Board::new(partial, (self.progress, self.pace.clock), runs);
        std::thread::scope(|scope| {
            let (board, md5s) = (&board, &md5s);
            let failed = &|error| board.fail(error);
            // It counts before the sums ask whether anybody still fetches.
            self.one_more(scope, board, bringing);
            let at_once = if partial.is_on_ssd() && !self.asks_freely { SUMMING } else { 1 };
            let shares = if copy.crc64nvme.is_none() { shared(parts, at_once) } else { Vec::new() };
            for numbers in shares {
                let sums = move || {
                    let is_over = || {
                        self.lanes.entered();
                        board.failed() || self.pace.wait.stopped()
                    };
                    if let Err(error) = sum_up(board, (parts, &numbers), md5s, &is_over) {
                        board.fail(error);
                    }
                };
                spawn(scope, ("bsp-download-sums", sums), failed);
            }
            board.watch(&|done| told(done.min(total), total));
        });
        board.ended()?;
        // Then not every part was summed up.
        if self.pace.wait.stopped() {
            return Err(TransferError::Stopped);
        }
        let md5s = md5s.into_inner().unwrap_or_else(PoisonError::into_inner);
        let md5s: Vec<Md5> = md5s.into_values().collect();
        let is_proven = proves(copy, partial, (&md5s, parts))?;
        // The MD5s were made from the file.
        if copy.crc64nvme.is_some() && self.look_again(partial)? > 0 {
            let other = io::ErrorKind::InvalidData.into();
            return Err(TransferError::file(text!("file.write"))(other));
        }
        Ok(is_proven)
    }

    /// Reads what `partial` has and forgets the pieces that are not what came; how many.
    fn look_again(&self, partial: &Partial) -> Result<usize, TransferError> {
        let is_over = || {
            self.lanes.entered();
            self.pace.wait.stopped()
        };
        let lost = partial.look_again(&is_over)?;
        // Then not every one was read.
        if is_over() { Err(TransferError::Stopped) } else { Ok(lost) }
    }

    /// Has one more thread wait for a lane when there is a run for it (module doc, Threads).
    fn one_more<'scope>(
        &'scope self,
        scope: &'scope Scope<'scope, '_>,
        board: &'scope Board<'scope>,
        bringing: Bringing<'scope>,
    ) {
        let Some(worker) = board.joins() else { return };
        let fetches = move || {
            let Some(lane) = self.lanes.take(self.pace.wait, self.first) else {
                return board.fail(TransferError::Stopped);
            };
            if worker.takes_next() {
                self.one_more(scope, board, bringing);
                self.fetch_runs(&worker, bringing, &lane);
            }
        };
        spawn(scope, ("bsp-download-part", fetches), &|error| board.fail(error));
    }

    /// Fetches the run of `worker`, and then the ends of those that are far behind (`share`), while nobody
    /// else waits for the `lane`.
    fn fetch_runs(&self, worker: &Worker<'_, '_>, bringing: Bringing<'_>, lane: &Lane<'_>) {
        let mut pages = Pages::default();
        loop {
            if let Err(error) = self.fetch_run(worker, bringing, &mut pages) {
                return worker.board().fail(error);
            }
            if lane.is_wanted() || !worker.helps() {
                return;
            }
        }
    }

    /// Fetches the run of `worker` on the lane its caller holds.
    fn fetch_run(
        &self,
        worker: &Worker<'_, '_>,
        bringing: Bringing<'_>,
        pages: &mut Pages,
    ) -> Result<(), TransferError> {
        let Some(piece) = worker.piece() else { return Ok(()) };
        let remote = RemoteRef::of_copy(bringing.copy);
        let seed = self.pace.clock.now().as_hns().cast_unsigned() ^ piece.start;
        let mut backoff = Backoff::new(seed);
        let mut into = Writing::new(worker, pages, piece);
        let fetched = loop {
            let from = into.piece.start;
            let fetched = self.attempt(&mut backoff, text!("call.read"), || {
                match into.fill(self.target, &remote, bringing.held) {
                    // A piece came before it broke: the line carries, and the tries begin anew.
                    Err(error) if into.piece.start > from && error.class() == ErrorClass::Later => {
                        tracing::debug!("A run goes on where it broke: {error}");
                        Ok(false)
                    }
                    ended => ended.map(|()| true),
                }
            });
            if !matches!(fetched, Ok(false)) {
                break fetched;
            }
        };
        match (fetched, into.failed) {
            (_, Some(error)) => Err(TransferError::file(text!("file.write"))(error)),
            // The object ends before the copy does.
            (Err(TransferError::Target(error)), None) if error.is(Problem::PastEnd) => {
                Err(TransferError::WrongCopy(Mismatch::Size))
            }
            (fetched, None) => fetched.map(|_whole| ()),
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
        // Whole, and another program has it while it takes its place.
        TransferError::File { source, .. } => is_held(source),
        _ => false,
    }
}

/// The numbers of `parts` for at most `threads` that sum them up: each takes a group by turns, so that all of
/// them follow the pieces.
fn shared(parts: PartPlan, threads: usize) -> Vec<Vec<u32>> {
    let numbers: Vec<u32> = (1..=parts.count()).collect();
    let groups: Vec<&[u32]> = numbers.chunks(AT_ONCE).collect();
    let threads = groups.len().min(threads);
    let own = |first| groups.iter().skip(first).step_by(threads).copied().flatten().copied();
    (0..threads).map(|first| own(first).collect()).collect()
}

/// Makes the MD5s of the parts `numbers` of a cut, each once its bytes are in the file, and puts them into
/// `md5s` by their numbers; not all of them when it `is_over` before.
fn sum_up(
    board: &Board<'_>,
    (parts, numbers): (PartPlan, &[u32]),
    md5s: &Mutex<BTreeMap<u32, Md5>>,
    is_over: &(dyn Fn() -> bool + Sync),
) -> Result<(), TransferError> {
    let source = board.source()?;
    let summing = Summing { source: &source, plan: parts, is_md5: true, is_crc: false, is_over };
    summing.run(
        numbers,
        &|group| {
            let last = group.last().and_then(|last| parts.part(*last));
            last.is_some_and(|last| board.waits_for(last.start + last.len))
        },
        &mut |number, Sum { md5, .. }| {
            let mut md5s = md5s.lock().unwrap_or_else(PoisonError::into_inner);
            md5s.extend(md5.map(|md5| (number, md5)));
        },
    )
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

/// A run on its way into the file.
struct Writing<'a, 'b, 'p> {
    worker: &'a Worker<'b, 'p>,
    pages: &'a mut Pages,
    /// The piece that comes now, and the sum of what came of it.
    piece: ByteRange,
    crc: Crc64Nvme,
    /// Where the first byte in `pages` goes, and how many are there.
    at: u64,
    held: usize,
    /// The end of what was asked for.
    until: u64,
    cut: Arc<Cut>,
    /// What comes now was on this PC already.
    is_here: bool,
    failed: Option<io::Error>,
}

impl<'a, 'b, 'p> Writing<'a, 'b, 'p> {
    fn new(worker: &'a Worker<'b, 'p>, pages: &'a mut Pages, piece: ByteRange) -> Self {
        let (at, until, cut) = (piece.start, piece.start, Arc::default());
        let (crc, is_here) = (Crc64Nvme::new(), false);
        Self { worker, pages, piece, crc, at, held: 0, until, cut, is_here, failed: None }
    }

    /// Fetches what is left of the run, which another connection may shorten meanwhile. What is `held` is
    /// not asked for. A file that does not take what came is no failure of the target: nothing is asked for
    /// again.
    fn fill(
        &mut self,
        target: &dyn Target,
        remote: &RemoteRef,
        held: Option<&HeldParts>,
    ) -> Result<(), TargetError> {
        let filled = self.brings(target, remote, held);
        if self.failed.is_some() {
            return Err(TargetError::new(Problem::Rejected, text!("call.read")));
        }
        filled
    }

    /// The same, whatever ends it. A target may hand on less at once than it was asked for.
    fn brings(
        &mut self,
        target: &dyn Target,
        remote: &RemoteRef,
        held: Option<&HeldParts>,
    ) -> Result<(), TargetError> {
        // An empty file has one piece without a byte.
        if self.piece.len == 0 {
            return self.lands().map_err(|_noted| TargetError::stopped(text!("call.read")));
        }
        while let Some(mut rest) = self.worker.rest() {
            self.until = rest.start + rest.len;
            if let Some(held) = held {
                self.is_here = true;
                let given = held.give(rest, self);
                self.is_here = false;
                if self.failed.is_some() {
                    return Err(TargetError::stopped(text!("call.read")));
                }
                let Err(missing) = given else { continue };
                // Some may have come before the file did not read on.
                let Some(now) = self.worker.rest() else { break };
                rest = ByteRange { len: missing.min(now.len), ..now };
                self.until = rest.start + rest.len;
            }
            self.cut = self.worker.asks();
            match target.fetch(remote, rest, self) {
                Ok(0) => {
                    let what = text!("copy.ends_early");
                    return Err(TargetError::new(Problem::PastEnd, what));
                }
                // Its call ends in the middle when another connection has the rest.
                Err(_) if self.failed.is_none() && self.worker.rest().is_none() => break,
                fetched => fetched?,
            };
        }
        Ok(())
    }

    /// Writes what is held, and goes on to the next piece of the run when this one is whole; an error
    /// when what was asked for goes on and the run does not.
    fn lands(&mut self) -> io::Result<()> {
        match self.worker.writes(self.pages, self.held, self.at) {
            Ok(true) => {}
            // Another connection brings the piece, from its start on.
            Ok(false) => return Err(stopped_error()),
            Err(error) => {
                let kind = error.kind();
                self.failed = Some(error);
                return Err(kind.into());
            }
        }
        self.at += u64::try_from(std::mem::take(&mut self.held)).unwrap_or(0);
        if self.at < self.piece.start + self.piece.len {
            return Ok(());
        }
        let crc64nvme = std::mem::replace(&mut self.crc, Crc64Nvme::new()).value();
        match self.worker.records(crc64nvme) {
            Some(next) => self.piece = next,
            None if self.at < self.until => return Err(stopped_error()),
            None => {}
        }
        Ok(())
    }
}

impl Sink for Writing<'_, '_, '_> {
    fn room(&mut self) -> &mut [u8] {
        let left = self.piece.start + self.piece.len - self.at;
        let left = usize::try_from(left).unwrap_or(usize::MAX).min(ROOM);
        self.pages.of(ROOM).get_mut(self.held..left).unwrap_or_default()
    }

    fn cut(&self) -> Option<&Cut> {
        Some(&self.cut)
    }

    fn came(&mut self, count: usize) -> io::Result<()> {
        let bytes = u64::try_from(count).unwrap_or(0);
        // Another connection brings the piece, from its start on.
        if !self.worker.came(bytes, self.is_here) {
            return Err(stopped_error());
        }
        let there = self.pages.first(self.held + count);
        self.crc.update(there.get(self.held..).unwrap_or_default());
        self.held += count;
        let at = self.at + u64::try_from(self.held).unwrap_or(0);
        if self.held < ROOM && at < self.piece.start + self.piece.len {
            return Ok(());
        }
        self.lands()
    }
}

#[cfg(test)]
mod tests;
