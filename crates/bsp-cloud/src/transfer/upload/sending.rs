//! The parts of an upload on their way, side by side (`super`, Side by side; Sums).
//!
//! # A part that is far slower than the others
//! It goes a second time (`crate::transfer::twice`). Both connections carry the same bytes and get the same
//! `ETag`, so it does not matter which one the target keeps. That is known only of an `ETag` that is the
//! part's MD5: nothing goes twice where it is of another kind.

use std::io::{self, Read};
use std::sync::Arc;

use bsp_i18n::text;

use super::book::Book;
use super::{FileUpload, Run, Uploading};
use crate::pace::{Watched, stopped_error};
use crate::target::{ByteRange, Piece, PieceDone, Problem, Proof, Session, TargetError};
use crate::transfer::file::Source;
use crate::transfer::small::arrived;
use crate::transfer::summing::{Sum, Summing, unread_as};
use crate::transfer::twice::{Took, Turn, Way};
use crate::transfer::{Backoff, Lane, PartPlan, TransferError, spawn};
use crate::verify::{FileStamp, bare_etag};

/// What the threads of a file's parts send.
struct Sending<'a> {
    file: &'a Source,
    plan: PartPlan,
    session: &'a Session,
    proof: Proof,
    /// As [`Run::is_resumed`].
    is_resumed: bool,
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
        file: &Source,
        stamp: FileStamp,
        run: &mut Run,
    ) -> Result<(), TransferError> {
        let (session, is_resumed) = (&run.session, run.is_resumed);
        let sending = Sending { file, plan: run.plan, session, proof: run.proof, is_resumed };
        let held: Vec<u32> = run.parts.iter().map(|part| part.number).collect();
        let missing: Vec<u32> =
            (1..=run.plan.count()).filter(|number| !held.contains(number)).collect();
        let is_ahead = run.proof == Proof::Ahead;
        // First those that wait for their sums.
        let summed = [if is_ahead { missing.as_slice() } else { &[] }, &held].concat();
        let book = Book::new(upload.journal, &mut run.parts, &mut run.journal, self.lanes.cap());
        let is_over = || book.failed();
        let summing = Summing {
            source: file,
            plan: run.plan,
            is_md5: is_ahead,
            is_crc: !is_ahead || upload.checksum,
            is_over: &is_over,
        };
        let sums = || {
            let is_near = |group: &[u32]| group.first().is_some_and(|own| book.waits_for(*own));
            let ended = summing.run(&summed, &is_near, &mut |part, sum| book.summed(part, sum));
            if let Err(error) = ended {
                book.fail(error);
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
                    let sums = move || {
                        self.lanes.entered();
                        sums();
                    };
                    spawn(scope, ("bsp-upload-sums", sums), failed);
                }
                for &number in &missing {
                    let Some(lane) = self.lane(book) else { break };
                    book.sends(if missing.last() == Some(&number) { u32::MAX } else { number });
                    let send = move || {
                        self.lanes.entered();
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
        let now = file.stamp().map_err(TransferError::file(text!("file.stamp")))?;
        if now == stamp { Ok(()) } else { Err(TransferError::FileChanged) }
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
        let seed = self.pace.clock.now().as_hns().cast_unsigned() ^ u64::from(number);
        let (mut backoff, way) = (Backoff::new(seed), Arc::new(Way::default()));
        let (mut unread, mut took) = (None, None);
        // A whole object is there after a try whose answer was lost.
        let is_whole = sending.session.upload_id.is_none();
        let mut may_be_there = sending.is_resumed;
        let sent = self.attempt(&mut backoff, text!("call.part"), || {
            if way.is_there() {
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
            sent.inspect_err(|_error| book.goes((number, range.len), None, &way))
        });
        match (sent, unread) {
            (Ok(Some(done)), _) => {
                let took = took.filter(|_| is_md5(&done));
                book.record(done);
                return took;
            }
            // Its second connection brought it.
            (Ok(None), _) => {}
            // A file that does not read says so itself.
            (Err(_), Some(error)) => book.fail(unread_as(error)),
            (Err(error), None) => book.fail(error),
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
            && let Some((number, way)) = book.slowest(self.pace.clock.now(), own)
            && let Some(range) = sending.plan.part(number)
            && let Some(sum) = book.sum_of(number)
        {
            let since = self.pace.clock.now();
            match self.send_once(sending, (number, range), sum, (&way, Turn::Second)).0 {
                Ok(Some(done)) => {
                    tracing::debug!("Part {number} was faster over another connection.");
                    self.progress.came(range.len);
                    book.record(done);
                    took = Some(Took { span: self.pace.clock.now().since(since), len: range.len });
                }
                Ok(None) => {}
                // Its first connection goes on.
                Err(error) => tracing::debug!("Part {number} did not go a second time: {error}"),
            }
        }
    }

    /// One try of a part over one of its connections; nothing when the other one had it there first. With
    /// it why the file could not be read, if it was that.
    fn send_once(
        &self,
        sending: &Sending<'_>,
        (number, range): (u32, ByteRange),
        sum: Sum,
        (way, turn): (&Way, Turn),
    ) -> (Result<Option<PieceDone>, TargetError>, Option<io::Error>) {
        let ByteRange { start, len } = range;
        let is_after = sending.proof == Proof::Checksum;
        let bytes = sending.file.body((start, start + len), is_after);
        let bytes = match turn {
            Turn::First => Watched::new(bytes, self.pace, self.progress),
            Turn::Second => Watched::beside(bytes, self.pace, self.progress),
        };
        let mut body = UntilThere { inner: bytes, way, turn };
        let Sum { md5, crc64nvme } = sum;
        let cut = Some(way.cut(turn));
        let piece = Piece { number, len, md5, crc64nvme, body: &mut body, cut };
        let sent = self.target.send(sending.session, piece);
        let passed = body.inner.passed();
        let mut bytes = body.inner.into_inner();
        let sent = sent.and_then(|done| match bytes.crc64nvme() {
            // What the target says it got is not what went.
            Some(own) if done.crc64nvme.is_some_and(|came| came != own) => {
                let why = text!("s3.damaged");
                Err(TargetError::of_call(Problem::Damaged, text!("call.part"), why))
            }
            Some(own) => Ok(PieceDone { crc64nvme: Some(own), ..done }),
            None => Ok(done),
        });
        let sent = match sent {
            Ok(done) => Ok(way.arrives(turn).then_some(done)),
            Err(_) if way.is_there() => Ok(None),
            Err(error) => Err(error),
        };
        if turn == Turn::First && !matches!(sent, Ok(Some(_))) {
            self.progress.take_back(passed);
        }
        (sent, bytes.failed())
    }
}

/// Whether the target names this part by its MD5.
fn is_md5(done: &PieceDone) -> bool {
    done.md5.is_some_and(|md5| bare_etag(&done.etag).eq_ignore_ascii_case(&md5.to_string()))
}

#[cfg(test)]
#[path = "sending_tests.rs"]
mod tests;
