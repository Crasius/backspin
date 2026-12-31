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
//! Before the object is made, what came is held against what a copy records ([`Transfer::like`],
//! [`holds`]), also when it came from a file here: by the CRC64NVME, or by the `ETag`, for which the video
//! is cut as it was cut for that copy ([`cut_of`]), whichever program did it: the count of parts in the
//! `ETag` says how (`super::parts`, The cut of an object that is there). Where no cut gives that count nothing
//! can be proven, and nothing is sent.
//!
//! What went is proven by the other target, as any upload is, with what can be known of a part:
//! - **Where the target makes a checksum of its own** that is the proof ([`Proof::Checksum`]): a part is
//!   summed up as it passes.
//! - **A video of one piece** has its MD5 in its copy's `ETag`, so it is there before the first byte
//!   ([`Stored::sum`]). Beside a checksum the `ETag` says nothing for sure, since a KMS key makes one that
//!   has the form of an MD5 and is none: then the piece is held in memory and summed up before it goes.
//! - **Any other part** is summed up as it passes too, and the answer to it has to name the MD5 of what
//!   went ([`Proof::Passing`]).
//! - **A target that wants the MD5 ahead of a part** says so by refusing the part without one. From
//!   then on a part is held in memory ([`super::HELD`]), summed up and sent.

use std::io::{self, Read};
use std::path::Path;

use bsp_i18n::text;

use super::summing::Sum;
use super::{PART_SIZE, PartPlan, Transfer, TransferError};
use crate::CloudCopy;
use crate::limit::Limits;
use crate::target::share::{Going, read_back};
use crate::target::{
    ByteRange, ErrorClass, PieceDone, Proof, RemoteRef, Target, TargetError, failure_of,
};
use crate::verify::{
    Crc64Nvme, FileStamp, Md5, Mismatch, PartHasher, bare_etag, count_of_parts, crc64_of_parts,
    etag_of_parts, is_of_parts, md5_kind,
};

/// How often a part's read begins again where it broke (our own).
const AGAIN: u32 = 2;
/// Bytes read at a time where nobody takes them (our own).
const BLOCK: usize = 1 << 18;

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

    /// The sums of a video of one piece, as far as the copy is sure to record them.
    pub(super) fn sum(self) -> Sum {
        let crc64nvme = self.copy.crc64nvme;
        let md5 = Md5::from_hex(&bare_etag(&self.copy.etag)).filter(|_| crc64nvme.is_none());
        Sum { md5, crc64nvme }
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

/// The cut whose parts the `ETag` of `copy` proves, the product's where a checksum does; `None` where
/// neither can (module doc).
pub(super) fn cut_of(copy: &CloudCopy, part_size: u64) -> Option<PartPlan> {
    let etag = bare_etag(&copy.etag);
    if copy.crc64nvme.is_some() {
        return Some(PartPlan::cut(copy.size, part_size));
    }
    // One that went up whole has the sum of all of it, however long it is.
    let parts = count_of_parts(&etag);
    let whole = || PartPlan::cut(copy.size, copy.size.as_bytes());
    let plan = parts.map_or_else(whole, |_| PartPlan::of_object(copy.size, part_size, &etag));
    (md5_kind(&etag) && plan.count() == parts.unwrap_or(1)).then_some(plan)
}

/// Whether `parts` are the bytes of `copy`, all of them in their order (module doc, Sums).
pub(super) fn holds(copy: &CloudCopy, parts: &[PieceDone]) -> Result<(), TransferError> {
    let own = |part: &PieceDone| (part.len, Sum { md5: part.md5, crc64nvme: part.crc64nvme });
    let own: Vec<_> = parts.iter().map(own).collect();
    is_of(copy, &own).map_err(TransferError::OtherVideo)
}

/// The same for a file of one piece with this length and these sums.
pub(super) fn holds_piece(copy: &CloudCopy, piece: (u64, Sum)) -> Result<(), TransferError> {
    is_of(copy, &[piece]).map_err(TransferError::OtherVideo)
}

/// [`Transfer::is_same`].
pub(super) fn is_same(
    transfer: &Transfer<'_>,
    own: Stored<'_>,
    other: &CloudCopy,
) -> Result<bool, TransferError> {
    if own.copy.size != other.size {
        return Ok(false);
    }
    let Some(plan) = cut_of(other, transfer.part_size.as_bytes()) else { return Ok(false) };
    let remote = RemoteRef::of_copy(own.copy);
    let mut memory = vec![0_u8; BLOCK];
    let mut parts = Vec::new();
    for number in 1..=plan.count() {
        let Some(range) = plan.part(number) else { return Ok(false) };
        let sum = transfer.attempt_on_lane(&mut transfer.backoff(), text!("call.read"), || {
            let mut body = own.body(&remote, range);
            // How it ended the body says.
            while body.read(&mut memory).is_ok_and(|read| read > 0) {}
            let (sum, failed) = body.ended();
            failed.map_or(Ok(sum), Err)
        })?;
        parts.push((range.len, sum));
    }
    Ok(is_of(other, &parts).is_ok())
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

/// Whether the file at `video` is the one `copy` is of: all of it read from its disk, past Windows'
/// cache, and held against what the copy records; not when the copy does not record enough to tell.
/// [`TransferError::Stopped`] once `is_over`, which is asked with every block.
pub fn holds_video(
    copy: &CloudCopy,
    video: &Path,
    is_over: &dyn Fn() -> bool,
) -> Result<bool, TransferError> {
    let failed = |error: io::Error| match error.kind() {
        io::ErrorKind::Interrupted => TransferError::Stopped,
        _ => TransferError::file(text!("file.read"))(error),
    };
    if std::fs::metadata(video).map_err(failed)?.len() != copy.size.as_bytes() {
        return Ok(false);
    }
    let Some(plan) = cut_of(copy, PART_SIZE) else { return Ok(false) };
    let cut = copy.crc64nvme.is_none().then(|| plan.part_size().as_bytes());
    let going = Going { limit: &Limits::default().down, is_hung_up: is_over };
    let back = read_back(video, cut, &going).map_err(failed)?;
    if copy.crc64nvme.is_some() {
        return Ok(back.size == copy.size.as_bytes() && copy.crc64nvme == Some(back.crc64nvme));
    }
    let len = |number: usize| u32::try_from(number + 1).ok().and_then(|own| plan.part(own));
    let parts = back.parts.iter().enumerate().map(|(at, md5)| {
        (len(at).map_or(0, |part| part.len), Sum { md5: Some(*md5), crc64nvme: None })
    });
    Ok(is_of(copy, &parts.collect::<Vec<_>>()).is_ok())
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
