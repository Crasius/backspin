//! A video that goes up right from its copy at another target, without a file on this PC
//! ([`Stored`]).
//!
//! # The bytes
//! A part is read from the copy while it goes out ([`Relayed`]), through the buffers of the two
//! connections. Every read asks for the very object the copy records (its `ETag`,
//! `crate::Target::open`), so a part is never made of two files. A line that breaks in the middle is
//! picked up where it broke, [`AGAIN`] times; then the part goes again as any other that failed. What
//! the copy's own target says of a failure decides what follows ([`TransferError::Source`]).
//!
//! # Sums
//! What came is held against what the copy records before the object is made ([`Stored::holds`]): by the
//! CRC64NVME, or by the `ETag`, for which the video is cut as it was cut for the copy ([`Stored::cut`]).
//! What went is proven by the other target, as any upload is, with what can be known of a part:
//! - **Where the target makes a checksum of its own** that is the proof ([`Proof::Checksum`]): a part is
//!   summed up as it passes.
//! - **A video of one piece** has its MD5 in its copy's `ETag`, so it is there before the first byte
//!   ([`Stored::sum`]).
//! - **Any other part** is summed up as it passes too, and the answer to it has to name the MD5 of what
//!   went ([`Proof::Passing`]).
//! - **A target that wants the MD5 ahead of a part** says so by refusing the part without one. From
//!   then on a part is held in memory, summed up and sent, at most [`HELD`] of them at a time.

use std::io::{self, Read};
use std::path::Path;
use std::sync::LazyLock;

use bsp_i18n::text;

use super::file::Source;
use super::summing::{Sum, Summing};
use super::{Lane, Lanes, PART_SIZE, PartPlan, TransferError};
use crate::CloudCopy;
use crate::target::{
    ByteRange, ErrorClass, PieceDone, Proof, RemoteRef, Target, TargetError, failure_of,
};
use crate::verify::{
    Crc64Nvme, FileStamp, Md5, Mismatch, PartHasher, bare_etag, crc64_of_parts, etag_of_parts,
    is_of_parts,
};
use crate::wait::Wait;

/// How often a part's read begins again where it broke (our own).
const AGAIN: u32 = 2;
/// Parts that are held in memory at once (our own): 128 MiB.
const HELD: usize = 8;

static ROOM: LazyLock<Lanes> = LazyLock::new(|| Lanes::new(HELD));

/// Room for one part in memory, once there is some; `None` when `wait` says stop.
pub(super) fn room(wait: &dyn Wait) -> Option<Lane<'static>> {
    ROOM.take(wait, false)
}

/// A copy a video is read from (module doc).
#[derive(Clone, Copy)]
pub struct Stored<'a> {
    pub at: &'a dyn Target,
    pub copy: &'a CloudCopy,
}

impl std::fmt::Debug for Stored<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Stored").field(&self.copy.object).finish()
    }
}

impl<'a> Stored<'a> {
    /// The video as it was read for the copy.
    pub(super) const fn stamp(self) -> FileStamp {
        FileStamp { size: self.copy.size, modified: self.copy.file_modified }
    }

    /// The cut its parts go in ([`cut_of`]).
    pub(super) fn cut(self, part_size: u64) -> PartPlan {
        cut_of(self.copy, part_size)
    }

    /// The sums of a video of one piece, as the copy records them.
    pub(super) fn sum(self) -> Sum {
        Sum { md5: Md5::from_hex(&bare_etag(&self.copy.etag)), crc64nvme: self.copy.crc64nvme }
    }

    /// What proves the parts of `plan` at `to` (module doc, Sums).
    pub(super) fn proof(self, plan: &PartPlan, to: &dyn Target) -> Proof {
        if to.proof() == Proof::Checksum {
            Proof::Checksum
        } else if plan.is_single() && self.sum().md5.is_some() {
            Proof::Ahead
        } else {
            Proof::Passing
        }
    }

    /// Whether `parts` are the copy's bytes, all of them in their order.
    pub(super) fn holds(self, parts: &[PieceDone]) -> Result<(), TransferError> {
        let own = |part: &PieceDone| (part.len, Sum { md5: part.md5, crc64nvme: part.crc64nvme });
        let own: Vec<_> = parts.iter().map(own).collect();
        is_of(self.copy, &own).map_err(TransferError::WrongCopy)
    }

    /// The bytes of `range`, asked for once they are wanted.
    pub(super) fn body(self, remote: &'a RemoteRef, range: ByteRange) -> Relayed<'a> {
        Relayed {
            at: self.at,
            remote,
            left: range,
            open: None,
            again: AGAIN,
            md5: PartHasher::new(),
            crc: Crc64Nvme::new(),
            failed: None,
        }
    }
}

/// The cut whose parts the `ETag` of `copy` proves; the product's where a checksum does (module doc).
fn cut_of(copy: &CloudCopy, part_size: u64) -> PartPlan {
    let etag = bare_etag(&copy.etag);
    let parts = etag.rsplit_once('-').and_then(|(_, count)| count.parse().ok()).unwrap_or(1);
    let cuts = [part_size, PART_SIZE].map(|size| PartPlan::cut(copy.size, size));
    let is_it = |cut: &&PartPlan| copy.crc64nvme.is_some() || cut.count() == parts;
    *cuts.iter().find(is_it).unwrap_or(&cuts[0])
}

/// Whether `parts`, the length and the sums of each in their order, make the video of `copy`.
fn is_of(copy: &CloudCopy, parts: &[(u64, Sum)]) -> Result<(), Mismatch> {
    if parts.iter().map(|(len, _)| len).sum::<u64>() != copy.size.as_bytes() {
        return Err(Mismatch::Size);
    }
    let crc = crc64_of_parts(parts.iter().map(|(len, sum)| (sum.crc64nvme, *len)));
    if let (Some(own), Some(crc)) = (copy.crc64nvme, crc) {
        return (own == crc).then_some(()).ok_or(Mismatch::Checksum);
    }
    let etag = bare_etag(&copy.etag);
    let md5s: Vec<_> = parts.iter().map(|(_, sum)| sum.md5).collect();
    let is_same = etag_of_parts(&md5s, !is_of_parts(&etag)).is_some_and(|own| own == etag);
    is_same.then_some(()).ok_or(Mismatch::Etag)
}

/// Whether the file at `video` is the one `copy` is of: read whole and held against what the copy
/// records. [`TransferError::Stopped`] when `wait` says stop meanwhile.
pub fn holds_video(copy: &CloudCopy, video: &Path, wait: &dyn Wait) -> Result<bool, TransferError> {
    let source = Source::open(video).map_err(TransferError::file(text!("file.open")))?;
    let stamp = source.stamp().map_err(TransferError::file(text!("file.stamp")))?;
    if stamp.size != copy.size {
        return Ok(false);
    }
    let plan = cut_of(copy, PART_SIZE);
    let is_crc = copy.crc64nvme.is_some();
    let is_over = || wait.stopped();
    let summing = Summing { source: &source, plan, is_md5: !is_crc, is_crc, is_over: &is_over };
    let numbers: Vec<u32> = (1..=plan.count()).collect();
    let mut parts = Vec::new();
    summing.run(&numbers, &|_group| !wait.stopped(), &mut |number, sum| {
        parts.push((plan.part(number).map_or(0, |part| part.len), sum));
    })?;
    if wait.stopped() { Err(TransferError::Stopped) } else { Ok(is_of(copy, &parts).is_ok()) }
}

/// The bytes of a part on their way from the copy (module doc).
pub(super) struct Relayed<'a> {
    at: &'a dyn Target,
    remote: &'a RemoteRef,
    left: ByteRange,
    open: Option<Box<dyn Read + Send + 'a>>,
    again: u32,
    md5: PartHasher,
    crc: Crc64Nvme,
    failed: Option<TargetError>,
}

impl Relayed<'_> {
    /// Asks the copy's target for the bytes, before anything is said to the other one.
    pub(super) fn opened(&mut self) -> Result<(), TargetError> {
        if self.open.is_none() && self.left.len > 0 {
            self.open = Some(self.at.open(self.remote, self.left)?);
        }
        Ok(())
    }

    /// The sums of the part when it was read to its end, and why the copy did not give the rest.
    pub(super) fn ended(self) -> (Sum, Option<TargetError>) {
        if self.left.len > 0 {
            return (Sum::default(), self.failed);
        }
        let (md5, crc64nvme) = (Some(self.md5.finish()), Some(self.crc.value()));
        (Sum { md5, crc64nvme }, self.failed)
    }

    fn next(&mut self, into: &mut [u8]) -> Result<usize, TargetError> {
        loop {
            self.opened()?;
            let Some(open) = &mut self.open else { return Ok(0) };
            let error = match open.read(into) {
                Ok(0) => io::ErrorKind::UnexpectedEof.into(),
                Ok(read) => return Ok(read),
                Err(error) => error,
            };
            self.open = None;
            let error = failure_of(text!("call.read"), &error);
            if self.again == 0 || error.class() != ErrorClass::Later {
                return Err(error);
            }
            self.again -= 1;
        }
    }
}

impl Read for Relayed<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let room = usize::try_from(self.left.len).unwrap_or(usize::MAX).min(into.len());
        let into = into.get_mut(..room).unwrap_or_default();
        if into.is_empty() {
            return Ok(0);
        }
        let read = match self.next(into) {
            Ok(read) => read,
            Err(error) => {
                self.failed = Some(error.clone());
                return Err(io::Error::other(error));
            }
        };
        let came = into.get(..read).unwrap_or_default();
        self.md5.update(came);
        self.crc.update(came);
        self.left = self.left.from(u64::try_from(read).unwrap_or(0));
        if self.left.len == 0 {
            // The connection goes back for the next part before this one is answered.
            self.open = None;
        }
        Ok(read)
    }
}

#[cfg(test)]
#[path = "stored_tests.rs"]
mod tests;
