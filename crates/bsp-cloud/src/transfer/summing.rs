//! The sums of a file's parts, read from the disk ([`Summing`]): up to [`AT_ONCE`] parts are read and
//! summed together (`crate::sums`).
//!
//! What they are read into is taken from [`READ`] for each group anew, so many files that go or come at once
//! hold no more of it together, and one that waits for its next parts holds none.

use bsp_i18n::text;

use super::file::Source;
use super::memory::Memory;
use super::{PartPlan, TransferError};
use crate::pages::Pages;
use crate::sums::{AT_ONCE, Md5s};
use crate::target::ByteRange;
use crate::verify::{Crc64Nvme, Md5};
use crate::wait::StopSignal;

/// The memory files are read into for their sums, of this process (module doc; our own): two groups from a
/// hard disk, or 32 from an SSD.
static READ: Memory = Memory::of(64 << 20);

/// The sums of a part, those that are asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Sum {
    pub(super) md5: Option<Md5>,
    pub(super) crc64nvme: Option<u64>,
}

/// What of a file is summed up, and how.
#[derive(Clone, Copy)]
pub(super) struct Summing<'a> {
    pub(super) source: &'a Source,
    pub(super) plan: PartPlan,
    pub(super) is_md5: bool,
    pub(super) is_crc: bool,
    /// Whether nobody wants the sums any more; asked before every read, on the thread that reads.
    pub(super) is_over: &'a (dyn Fn() -> bool + Sync),
}

impl Summing<'_> {
    /// Sums up the parts `numbers` in their order and hands each to `each`. `may_go` is asked before
    /// a group is read, and may wait; the first no ends it.
    pub(super) fn run(
        self,
        numbers: &[u32],
        may_go: &dyn Fn(&[u32]) -> bool,
        each: &mut dyn FnMut(u32, Sum),
    ) -> Result<(), TransferError> {
        // Whoever holds some of it only reads, so nobody has to end this wait.
        let nobody = StopSignal::new();
        for group in numbers.chunks(AT_ONCE) {
            if !may_go(group) {
                return Ok(());
            }
            let room = u64::try_from(group.len() * self.source.block()).unwrap_or(u64::MAX);
            let _held = READ.take(&nobody, room);
            if !self.group(group, each)? {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Whether the group came to its end.
    fn group(self, group: &[u32], each: &mut dyn FnMut(u32, Sum)) -> Result<bool, TransferError> {
        let mut pages: [Pages; AT_ONCE] = Default::default();
        let mut bodies = [const { None }; AT_ONCE];
        let mut longest = 0;
        for (own, number) in bodies.iter_mut().zip(group) {
            let ByteRange { start, len } =
                self.plan.part(*number).ok_or(TransferError::FileChanged)?;
            longest = longest.max(len);
            *own = Some(self.source.body((start, start + len), false));
        }
        let (mut md5s, mut crcs) = (Md5s::new(), [Crc64Nvme::new(); AT_ONCE]);
        let block = self.source.block();
        for _ in (0..longest).step_by(block) {
            let mut read = [0; AT_ONCE];
            for ((pages, body), read) in pages.iter_mut().zip(&mut bodies).zip(&mut read) {
                if (self.is_over)() {
                    return Ok(false);
                }
                if let Some(body) = body {
                    *read = body.fill(pages.of(block)).map_err(unread_as)?;
                }
            }
            let mut bytes = [&[][..]; AT_ONCE];
            for ((own, pages), read) in bytes.iter_mut().zip(&pages).zip(read) {
                *own = pages.first(read);
            }
            if self.is_md5 {
                md5s.update(bytes);
            }
            for (crc, own) in crcs.iter_mut().zip(bytes).filter(|_| self.is_crc) {
                crc.update(own);
            }
        }
        for ((number, md5), crc) in group.iter().zip(md5s.finish()).zip(crcs) {
            let md5 = self.is_md5.then_some(md5);
            each(*number, Sum { md5, crc64nvme: self.is_crc.then(|| crc.value()) });
        }
        Ok(true)
    }
}

/// Why a file did not read: one that ends before its length is another one by now.
pub(super) fn unread_as(error: std::io::Error) -> TransferError {
    if error.kind() == std::io::ErrorKind::UnexpectedEof {
        return TransferError::FileChanged;
    }
    TransferError::file(text!("file.read"))(error)
}
