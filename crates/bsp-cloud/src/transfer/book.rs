//! The parts of one file on their way (`super::upload`, Side by side): a part read from the
//! disk, and the book the threads of a file's parts share. The book holds the finished parts,
//! the journal and the first failure under one lock, so parts that finish at the same moment
//! are recorded one after another and the journal on the disk is always a whole one
//! (`bsp_store::atomic`).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{PartPlan, TransferError};
use crate::journal::{self, Journal};
use crate::target::PieceDone;
use crate::verify::{Crc64Nvme, Md5};

/// One part read from the file, on its way.
pub(super) struct Part {
    pub(super) number: u32,
    pub(super) md5: Md5,
    pub(super) crc64nvme: Option<u64>,
    pub(super) bytes: Vec<u8>,
}

/// What the threads of one file's parts share (module doc).
pub(super) struct Book<'r> {
    pub(super) journal_file: &'r Path,
    pub(super) kept: Mutex<Kept<'r>>,
}

/// The finished parts, the journal that names them and the first failure, under one lock.
pub(super) struct Kept<'r> {
    pub(super) parts: &'r mut Vec<PieceDone>,
    pub(super) journal: &'r mut Option<Journal>,
    pub(super) failure: Option<TransferError>,
}

impl<'r> Book<'r> {
    fn kept(&self) -> MutexGuard<'_, Kept<'r>> {
        // A thread that panicked while it held the book ends the upload with its panic; what
        // it left is not read again.
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records a finished part and writes the journal.
    pub(super) fn record(&self, done: PieceDone) {
        let mut kept = self.kept();
        journal::place(kept.parts, done.clone());
        let Some(journal) = kept.journal.as_mut() else { return };
        journal.record(done);
        if let Err(error) = journal.save(self.journal_file) {
            kept.failure
                .get_or_insert(TransferError::File { what: "write the journal", source: error });
        }
    }

    /// Notes why the upload ends; the first failure stays.
    pub(super) fn fail(&self, error: TransferError) {
        self.kept().failure.get_or_insert(error);
    }

    pub(super) fn failed(&self) -> bool {
        self.kept().failure.is_some()
    }

    /// The first failure, once every part's thread has ended.
    pub(super) fn ended(self) -> Result<(), TransferError> {
        let kept = self.kept.into_inner().unwrap_or_else(PoisonError::into_inner);
        kept.failure.map_or(Ok(()), Err)
    }
}

/// Reads part `number` of `plan` from `file` and hashes it; a file that ends before the part
/// does is a file that changed.
pub(super) fn read_part(
    mut file: &File,
    plan: &PartPlan,
    number: u32,
    checksum: bool,
) -> Result<Part, TransferError> {
    let range = plan.part(number).ok_or(TransferError::FileChanged)?;
    let len = usize::try_from(range.len).map_err(|_| TransferError::FileChanged)?;
    let mut bytes = vec![0_u8; len];
    let read = file.seek(SeekFrom::Start(range.start)).and_then(|_| file.read_exact(&mut bytes));
    match read {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err(TransferError::FileChanged);
        }
        Err(error) => return Err(TransferError::File { what: "read the file", source: error }),
    }
    let crc64nvme = checksum.then(|| Crc64Nvme::of(&bytes));
    Ok(Part { number, md5: Md5::of(&bytes), crc64nvme, bytes })
}
