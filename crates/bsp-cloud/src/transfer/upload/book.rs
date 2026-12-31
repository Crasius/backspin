//! What the threads of one file's upload share (`super`, Side by side; Sums): the parts that are at
//! the target, the journal that names them, the sums and the first failure, under one lock.
//!
//! The journal on the disk is always a whole one (`bsp_store::atomic`). It names every part, so it is as long
//! as the file has parts, and it goes to the disk at most every [`APART`] and once more when the parts end,
//! however they do. A program that dies sends again what arrived since.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use bsp_i18n::text;
use bsp_model::time::{TimeSpan, Timestamp};

use super::super::TransferError;
use super::super::summing::Sum;
use super::gives_up;
use super::twice::{Going, Took, Way};
use crate::journal::{self, Journal};
use crate::target::PieceDone;
use crate::verify::Md5;

/// How far apart the journal is written while parts go (our own): a fast line has twenty and more a second.
const APART: TimeSpan = TimeSpan::from_secs(1);

/// The book of an upload (module doc).
pub(super) struct Book<'r> {
    journal_file: &'r Path,
    kept: Mutex<Kept<'r>>,
    /// Notified when a part begins to go or is summed up, and by the first failure.
    changed: Condvar,
    /// How many parts the sums are ahead of the sends at most: as many as go at once. So what a hard
    /// disk read for them is still in the system's cache when it goes out.
    ahead: u32,
}

struct Kept<'r> {
    parts: &'r mut Vec<PieceDone>,
    journal: &'r mut Journal,
    /// When the journal was written last, and whether it has a part since.
    written: Timestamp,
    is_behind: bool,
    /// The part that began to go last.
    sending: u32,
    /// The parts on their way.
    going: Going,
    sums: BTreeMap<u32, Sum>,
    failure: Option<TransferError>,
}

impl<'r> Book<'r> {
    /// The book of an upload whose `journal` is on the disk as it is `now`.
    pub(super) fn new(
        journal_file: &'r Path,
        parts: &'r mut Vec<PieceDone>,
        journal: &'r mut Journal,
        (ahead, now): (usize, Timestamp),
    ) -> Self {
        let kept = Kept {
            parts,
            journal,
            written: now,
            is_behind: false,
            sending: 0,
            going: Going::default(),
            sums: BTreeMap::new(),
            failure: None,
        };
        let ahead = u32::try_from(ahead).unwrap_or(u32::MAX);
        Self { journal_file, kept: Mutex::new(kept), changed: Condvar::new(), ahead }
    }

    fn kept(&self) -> MutexGuard<'_, Kept<'r>> {
        // A thread that panicked while it held the book ends the upload with its panic; what
        // it left is not read again.
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records a part that finished `now`, and writes the journal when it is due (module doc).
    pub(super) fn record(&self, done: PieceDone, now: Timestamp) {
        let mut kept = self.kept();
        kept.going.is_there(done.number);
        journal::place(kept.parts, done.clone());
        kept.journal.record(done);
        kept.is_behind = true;
        if now.since(kept.written) >= APART {
            kept.written = now;
            kept.write(self.journal_file);
            if kept.failure.is_some() {
                self.changed.notify_all();
            }
        }
    }

    /// Enters the sums of part `number`. One that is at the target already must have the sums it
    /// went with.
    pub(super) fn summed(&self, number: u32, sum: Sum) {
        let mut kept = self.kept();
        let went = kept.parts.iter().find(|part| part.number == number);
        let is_other = went.is_some_and(|went| {
            let differs = |md5: Md5| went.md5.is_some_and(|went| went != md5);
            sum.md5.is_some_and(differs)
                || sum.crc64nvme.is_some_and(|crc| went.crc64nvme.is_some_and(|went| went != crc))
        });
        kept.sums.insert(number, sum);
        drop(kept);
        if is_other {
            self.fail(TransferError::FileChanged);
        }
        self.changed.notify_all();
    }

    /// The sums of part `number`, once they are there; `None` when the upload ended before.
    pub(super) fn sum_of(&self, number: u32) -> Option<Sum> {
        let is_awaited =
            |kept: &mut Kept<'_>| kept.failure.is_none() && !kept.sums.contains_key(&number);
        let kept = self.changed.wait_while(self.kept(), is_awaited);
        let kept = kept.unwrap_or_else(PoisonError::into_inner);
        kept.sums.get(&number).copied().filter(|_| kept.failure.is_none())
    }

    /// Part `number` begins to go; they go in rising order. The last one is followed by a number that
    /// no part has.
    pub(super) fn sends(&self, number: u32) {
        self.kept().sending = number;
        self.changed.notify_all();
    }

    /// [`Going::goes`] of a part; its call ends when the upload was given up before.
    pub(super) fn goes(&self, part: (u32, u64), since: Option<Timestamp>, way: &Arc<Way>) {
        let mut kept = self.kept();
        kept.going.goes(part, since, way);
        let is_given_up = kept.failure.as_ref().is_some_and(gives_up);
        drop(kept);
        if is_given_up {
            way.ends();
        }
    }

    /// [`Going::slowest`] of the parts, once all are on their way.
    pub(super) fn slowest(&self, now: Timestamp, took: Took) -> Option<(u32, Arc<Way>)> {
        let mut kept = self.kept();
        let took = kept.going.counts(took);
        let is_last = kept.failure.is_none() && kept.sending == u32::MAX;
        if is_last { kept.going.slowest(now, took) } else { None }
    }

    /// Waits until the sends come near part `number`; `false` when the upload ended.
    pub(super) fn waits_for(&self, number: u32) -> bool {
        let is_far = |kept: &mut Kept<'_>| {
            kept.failure.is_none() && kept.sending.saturating_add(self.ahead) < number
        };
        let kept = self.changed.wait_while(self.kept(), is_far);
        kept.unwrap_or_else(PoisonError::into_inner).failure.is_none()
    }

    /// Notes why the upload ends; the first failure stays. Of one that is given up the parts on their way
    /// end too: nobody goes on with them.
    pub(super) fn fail(&self, error: TransferError) {
        let mut kept = self.kept();
        let ways = if gives_up(&error) { kept.going.ways() } else { Vec::new() };
        kept.failure.get_or_insert(error);
        drop(kept);
        self.changed.notify_all();
        for way in ways {
            way.ends();
        }
    }

    pub(super) fn failed(&self) -> bool {
        self.kept().failure.is_some()
    }

    /// The first failure, once every thread of the upload has ended; the journal names every part then.
    pub(super) fn ended(self) -> Result<(), TransferError> {
        let mut kept = self.kept.into_inner().unwrap_or_else(PoisonError::into_inner);
        if kept.is_behind {
            kept.write(self.journal_file);
        }
        kept.failure.map_or(Ok(()), Err)
    }
}

impl Kept<'_> {
    fn write(&mut self, journal_file: &Path) {
        self.is_behind = false;
        if let Err(error) = self.journal.save(journal_file) {
            let error = TransferError::file(text!("file.write_journal"))(error);
            self.failure.get_or_insert(error);
        }
    }
}
