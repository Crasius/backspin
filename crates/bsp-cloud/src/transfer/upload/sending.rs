//! The parts of an upload on their way, side by side (`super`, Side by side; Sums).
//!
//! # A part that is far slower than the others
//! It goes a second time (`super::twice`). Both connections carry the same bytes and get the same
//! `ETag`, so it does not matter which one the target keeps. That is known only of an `ETag` that is the
//! part's MD5: nothing goes twice where it is of another kind.
//!
//! **Nor does a part that comes right from another target** ([`Bytes::Stored`]): nobody has its sum before
//! it passed, so a second connection would wait for it for ever, and it would cost a second read of the copy.

use std::io::{self, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bsp_i18n::text;

use super::book::Book;
use super::bytes::{Bytes, Unread, held_against};
use super::twice::{Took, Turn, Way};
use super::{FileUpload, Run, Uploading};
use crate::pace::{Watched, stopped_error};
use crate::target::{
    ByteRange, Piece, PieceDone, Problem, Proof, Session, TargetError, failure_of,
};
use crate::transfer::small::arrived;
use crate::transfer::stored::holds_piece;
use crate::transfer::summing::{Sum, Summing};
use crate::transfer::{Backoff, Lane, PartPlan, TransferError, spawn};
use crate::verify::{FileStamp, bare_etag};

/// What the threads of a file's parts send.
struct Sending<'a> {
    bytes: &'a Bytes<'a>,
    plan: PartPlan,
    session: &'a Session,
    proof: Proof,
    /// As [`Run::is_resumed`].
    is_resumed: bool,
    /// The target wants the MD5 ahead of a part (`crate::transfer::stored`, Sums).
    is_held: AtomicBool,
}

impl Sending<'_> {
    /// Whether a part may go a second time: one of the file here whose sum is made ahead of it (module
    /// doc).
    const fn may_go_twice(&self) -> bool {
        matches!((self.bytes, self.proof), (Bytes::File(_), Proof::Ahead))
    }
}

/// The bytes of a part, until it is there.
struct UntilThere<'a, R> {
    inner: R,
    way: &'a Way,
    turn: Turn,
}

impl<R: Read> Read for UntilThere<'_, R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.way.is_there() {
            return Err(stopped_error());
        }
        let read = self.inner.read(into)?;
        self.way.passes(self.turn, u64::try_from(read).unwrap_or(0));
        Ok(read)
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "the parts of a file on their way")]
impl Uploading<'_, '_> {
    /// Sends the parts the run does not have yet, side by side, and sums up what has to be (`super`,
    /// Side by side; Sums; One file, steps 2 and 3).
    pub(super) fn send_parts(
        &self,
        upload: &FileUpload<'_>,
        bytes: &Bytes<'_>,
        stamp: FileStamp,
        run: &mut Run,
    ) -> Result<(), TransferError> {
        let (session, is_resumed) = (&run.session, run.is_resumed);
        // What goes as one piece is an object at once, so its sums are made before.
        let is_held =
            AtomicBool::new(run.proof == Proof::Passing && run.session.upload_id.is_none());
        let (plan, proof) = (run.plan, run.proof);
        let sending = Sending { bytes, plan, session, proof, is_resumed, is_held };
        let held: Vec<u32> = run.parts.iter().map(|part| part.number).collect();
        let missing: Vec<u32> =
            (1..=run.plan.count()).filter(|number| !held.contains(number)).collect();
        let is_ahead = run.proof == Proof::Ahead;
        // First those that wait for their sums. A copy's parts are not read before they go.
        let summed = match bytes {
            Bytes::File(_) => [if is_ahead { missing.as_slice() } else { &[] }, &held].concat(),
            Bytes::Stored { .. } => Vec::new(),
        };
        let start = (self.lanes.cap(), self.pace.clock.now());
        let book = Book::new(upload.journal, &mut run.parts, &mut run.journal, start);
        let is_over = || {
            self.lanes.entered();
            // With every part there already, nobody waits for a lane and hears it.
            book.failed() || self.pace.wait.stopped()
        };
        let sums = || {
            let source = match bytes {
                Bytes::File(source) => source,
                Bytes::Stored { copy, .. } if is_ahead => return book.summed(1, copy.sum()),
                Bytes::Stored { .. } => return,
            };
            let summing = Summing {
                source,
                plan,
                is_md5: is_ahead,
                is_crc: !is_ahead
                    || upload.checksum
                    || self.like.is_some_and(|copy| copy.crc64nvme.is_some()),
                is_over: &is_over,
            };
            let is_near = |group: &[u32]| group.first().is_some_and(|own| book.waits_for(*own));
            let ended = summing.run(&summed, &is_near, &mut |part, sum| book.summed(part, sum));
            if let Err(error) = ended {
                book.fail(error);
            } else if self.pace.wait.stopped() {
                // Then not every part was summed up.
                book.fail(TransferError::Stopped);
            }
        };
        if let [only] = *missing {
            book.sends(u32::MAX);
            sums();
            if let Some(_lane) = self.lane(&book) {
                let _took = self.send_part(&sending, &book, only);
            }
        } else {
            std::thread::scope(|scope| {
                let (book, sending, sums) = (&book, &sending, &sums);
                let failed = &|error| book.fail(error);
                if !summed.is_empty() {
                    spawn(scope, ("bsp-upload-sums", sums), failed);
                }
                for &number in &missing {
                    let Some(lane) = self.lane(book) else { break };
                    book.sends(if missing.last() == Some(&number) { u32::MAX } else { number });
                    let send = move || {
                        let took = self.send_part(sending, book, number);
                        self.send_slowest(sending, book, (took, &lane));
                        drop(lane);
                    };
                    spawn(scope, ("bsp-upload-part", send), failed);
                }
                book.sends(u32::MAX);
            });
        }
        book.ended()?;
        if bytes.stamp()? == stamp { Ok(()) } else { Err(TransferError::FileChanged) }
    }

    /// A lane for one more part, unless the upload ended.
    fn lane(&self, book: &Book<'_>) -> Option<Lane<'_>> {
        let lane = self.lanes.take(self.pace.wait, self.first);
        if lane.is_none() {
            book.fail(TransferError::Stopped);
        }
        lane.filter(|_| !book.failed())
    }

    /// Sends part `number` on the lane its caller holds and records it, or notes why it did not go. How
    /// long its connection took, when that is good for another one.
    fn send_part(&self, sending: &Sending<'_>, book: &Book<'_>, number: u32) -> Option<Took> {
        let sum = if sending.proof == Proof::Ahead {
            // None: the upload ended.
            book.sum_of(number)?
        } else {
            Sum::default()
        };
        let Some(range) = sending.plan.part(number) else {
            book.fail(TransferError::FileChanged);
            return None;
        };
        // A whole object is there after a try whose answer was lost.
        let is_whole = sending.session.upload_id.is_none();
        // What goes as one piece is an object at once.
        let like = self.like.filter(|_| is_whole && sending.proof == Proof::Ahead);
        if let Err(error) = like.map_or(Ok(()), |copy| holds_piece(copy, (range.len, sum))) {
            book.fail(error);
            return None;
        }
        let seed = self.pace.clock.now().as_hns().cast_unsigned() ^ u64::from(number);
        let (mut backoff, way) = (Backoff::new(seed), Arc::new(Way::default()));
        let (mut unread, mut took) = (None, None);
        let mut may_be_there = sending.is_resumed;
        let sent = self.attempt(&mut backoff, text!("call.part"), || {
            if way.is_there() || book.failed() {
                return Ok(None);
            }
            if is_whole
                && std::mem::replace(&mut may_be_there, true)
                && let Some(done) = arrived(self.target, sending.session, (range.len, sum))?
            {
                return Ok(Some(done));
            }
            let since = self.pace.clock.now();
            way.begins();
            book.goes((number, range.len), Some(since), &way);
            let (sent, failed) = self.send_once(sending, (number, range), sum, (&way, Turn::First));
            unread = failed;
            took = Some(Took { span: self.pace.clock.now().since(since), len: range.len });
            sent.or_else(|error| {
                book.goes((number, range.len), None, &way);
                // Another part's failure ended this one, or it is no use to wait for a next try.
                if book.failed() { Ok(None) } else { Err(error) }
            })
        });
        match (sent, unread) {
            (Ok(Some(done)), _) => {
                let took = took.filter(|_| sending.may_go_twice() && is_md5(&done));
                book.record(done, self.pace.clock.now());
                return took;
            }
            // Its second connection brought it, or the upload ended.
            (Ok(None), _) => {}
            // What does not read says so itself, unless the upload was stopped.
            (Err(error), Some(unread)) if !matches!(error, TransferError::Stopped) => {
                book.fail(unread.into());
            }
            (Err(error), _) => book.fail(error),
        }
        None
    }

    /// Sends the parts that would take longest a second time, as long as this connection is faster (module
    /// doc, A part that is far slower than the others). It `took` that long for its last one.
    fn send_slowest(
        &self,
        sending: &Sending<'_>,
        book: &Book<'_>,
        (mut took, lane): (Option<Took>, &Lane<'_>),
    ) {
        while let Some(own) = took.take()
            && !lane.is_wanted()
            && !self.pace.wait.stopped()
            && let Some((number, way)) = book.slowest(self.pace.clock.now(), own)
            && let Some(range) = sending.plan.part(number)
            && let Some(sum) = book.sum_of(number)
        {
            let since = self.pace.clock.now();
            match self.send_once(sending, (number, range), sum, (&way, Turn::Second)).0 {
                Ok(Some(done)) => {
                    tracing::debug!("Part {number} was faster over another connection.");
                    self.progress.came(range.len);
                    book.record(done, self.pace.clock.now());
                    took = Some(Took { span: self.pace.clock.now().since(since), len: range.len });
                }
                Ok(None) => {}
                // Its first connection goes on.
                Err(error) => tracing::debug!("Part {number} did not go a second time: {error}"),
            }
        }
    }

    /// One try of a part over one of its connections; nothing when the other one had it there first. With
    /// it why its bytes could not be read, if it was that.
    fn send_once(
        &self,
        sending: &Sending<'_>,
        (number, range): (u32, ByteRange),
        sum: Sum,
        (way, turn): (&Way, Turn),
    ) -> (Result<Option<PieceDone>, TargetError>, Option<Unread>) {
        let is_passing = sending.proof == Proof::Passing;
        if is_passing && sending.is_held.load(Ordering::Relaxed) {
            return self.send_held(sending, (number, range));
        }
        let (sent, unread, passed) = self.send_read(sending, (number, range), sum, (way, turn));
        let sent = match sent {
            Ok(done) => Ok(way.arrives(turn).then_some(done)),
            Err(_) if way.is_there() => Ok(None),
            Err(error) => Err(error),
        };
        if turn == Turn::First && !matches!(sent, Ok(Some(_))) {
            self.progress.take_back(passed);
        }
        match sent {
            // It may want the MD5 ahead (`crate::transfer::stored`, Sums).
            Err(error)
                if is_passing
                    && unread.is_none()
                    && matches!(error.problem, Problem::Rejected | Problem::Unsupported) =>
            {
                tracing::info!("A part goes again with its MD5 ahead: {error}");
                sending.is_held.store(true, Ordering::Relaxed);
                self.send_held(sending, (number, range))
            }
            sent => (sent, unread),
        }
    }

    /// Sends a part as it is read, and holds what the target says of it against what went. With it why its
    /// bytes could not be read, and how many passed.
    fn send_read(
        &self,
        sending: &Sending<'_>,
        (number, range): (u32, ByteRange),
        sum: Sum,
        (way, turn): (&Way, Turn),
    ) -> (Result<PieceDone, TargetError>, Option<Unread>, u64) {
        let mut passing = match sending.bytes.part(range, sending.proof == Proof::Checksum) {
            Ok(passing) => passing,
            Err(error) => return (Err(error.clone()), Some(Unread::Copy(error)), 0),
        };
        let inner = match turn {
            Turn::First => Watched::new(&mut passing, self.pace, self.progress),
            Turn::Second => Watched::beside(&mut passing, self.pace, self.progress),
        };
        let mut body = UntilThere { inner, way, turn };
        let Sum { md5, crc64nvme } = sum;
        let cut = Some(way.cut(turn));
        let piece = Piece { number, len: range.len, md5, crc64nvme, body: &mut body, cut };
        let sent = self.target.send(sending.session, piece);
        let passed = body.inner.passed();
        let (own, mut unread) = passing.ended();
        let is_other_crc = crc64nvme.zip(own.crc64nvme).is_some_and(|(told, own)| told != own);
        if is_other_crc || md5.zip(own.md5).is_some_and(|(told, own)| told != own) {
            unread = Some(Unread::Other);
        }
        let sent = match (sent, &unread) {
            // It decides what follows, not what the target made of half a part.
            (Err(_), Some(Unread::Copy(error))) => Err(error.clone()),
            (Err(_), Some(Unread::Other)) => {
                Err(TargetError::new(Problem::Replaced, text!("copy.etag")))
            }
            // What was told beside an MD5 that went ahead is as sure as that.
            (sent, _) => {
                let own = Sum { crc64nvme: own.crc64nvme.or(crc64nvme), ..own };
                sent.and_then(|done| held_against(done, own, sending.proof))
            }
        };
        (sent, unread, passed)
    }

    /// Sends a part of a copy from memory, so its MD5 goes ahead of it.
    fn send_held(
        &self,
        sending: &Sending<'_>,
        (number, range): (u32, ByteRange),
    ) -> (Result<Option<PieceDone>, TargetError>, Option<Unread>) {
        let Some(_room) = self.room(range.len) else {
            return (Err(TargetError::stopped(text!("call.part"))), None);
        };
        let held = sending.bytes.part(range, true).and_then(|mut passing| {
            let mut held = Vec::with_capacity(usize::try_from(range.len).unwrap_or(0));
            let read = passing.read_to_end(&mut held);
            read.map_err(|error| failure_of(text!("call.read"), &error))?;
            Ok((held, passing.ended().0))
        });
        let (held, Sum { md5, crc64nvme }) = match held {
            Ok(held) => held,
            Err(error) => return (Err(error.clone()), Some(Unread::Copy(error))),
        };
        let like = self.like.filter(|_| sending.session.upload_id.is_none());
        let own = (range.len, Sum { md5, crc64nvme });
        if like.is_some_and(|copy| holds_piece(copy, own).is_err()) {
            let other = TargetError::new(Problem::Replaced, text!("copy.etag"));
            return (Err(other), Some(Unread::Other));
        }
        let mut body = Watched::new(held.as_slice(), self.pace, self.progress);
        let piece =
            Piece { number, len: range.len, md5, crc64nvme: None, body: &mut body, cut: None };
        let sent = self.target.send(sending.session, piece);
        if sent.is_err() {
            self.progress.take_back(body.passed());
        }
        (sent.map(|done| Some(PieceDone { crc64nvme, ..done })), None)
    }
}

/// Whether the target names this part by its MD5.
fn is_md5(done: &PieceDone) -> bool {
    done.md5.is_some_and(|md5| bare_etag(&done.etag).eq_ignore_ascii_case(&md5.to_string()))
}

#[cfg(test)]
#[path = "sending_tests.rs"]
mod tests;
