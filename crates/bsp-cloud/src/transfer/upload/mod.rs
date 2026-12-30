//! The upload of one file (`docs/architecture.md`, Cloud, The upload, safe against a crash); a clip
//! with what lies beside it is `super::clip`'s.
//!
//! # One file
//! [`Transfer::upload_file`]:
//! 1. stamps the file (length, modified time) and looks for a journal. A journal that still
//!    describes this upload is picked up when the target holds its parts as it recorded them;
//!    the upload goes on with exactly the parts the journal lacks, wherever the gaps are. Any
//!    other journal is aborted at the target and removed, and the upload starts over
//!    (`crate::journal`, Resume). An upload that starts fresh first aborts what is unfinished
//!    of its object (`super::leftovers`) and takes a name that is free ([`crate::Target::free_name`]).
//! 2. sends the missing parts side by side (below, Side by side). The journal is written when
//!    the upload begins and after every part, in the order the parts finish.
//! 3. stamps the file again: a file that changed meanwhile is no copy; the upload is aborted.
//! 4. finishes the upload with the parts in their order and asks the target what it holds
//!    (`crate::verify`). A copy that is not what was sent is an error, and the object goes; an
//!    unverified one is returned as such.
//!
//! # Under a name of its own
//! Nothing is written over something that is there (`crate::target`, A name that is taken). When
//! somebody else takes the name before the object is made, what is there stays and the caller starts
//! over under another name (`super::clip`). An answer that was lost is no such case: what is there is
//! looked at, and when it is what was sent in this upload, it is the upload's own object.
//!
//! # Side by side
//! The thread that uploads the file walks the missing parts in rising order. For each it takes
//! a lane (`super::lanes`) and hands it to a thread (`bsp-upload-part`) that sends the part, records
//! it and ends. That thread reads the part from the disk as it goes out, right into the memory it is
//! encrypted from (`super::file`), so no part is ever whole in memory, and a part that goes again is read
//! again. As many parts are on their way as there are free lanes; a file with one part left sends it
//! itself. Each part waits out its own failures (`super::retry`), at most `TRIES` tries in a row,
//! and keeps its lane meanwhile. A part that runs out of tries is the upload's failure: the journal
//! and the upload at the target stay, so the next try of the clip resumes with the parts that are
//! missing (`super::retry`, Giving up), unless it is stuck (below).
//!
//! # Sums
//! What proves a part is the target's to show ([`Proof`]):
//! - **Its own checksum of the object**: the CRC64NVME of a part is made of the bytes as they go
//!   out, and the object's follows from them. Nothing is summed up before, and no MD5 is made.
//! - **Any other**: the MD5 of a part has to be there before its first byte goes. A thread beside
//!   the sends (`bsp-upload-sums`, `super::summing`) reads the parts ahead of them, several together, and a
//!   part waits for its sums.
//!
//! A resumed upload reads the parts that are at the target already once more and holds them against
//! the sums they went with: a file whose length and time are the same may still be another one.
//!
//! # From another target
//! A video that is not on this PC goes up right from a copy of it elsewhere ([`Transfer::reading`],
//! `super::stored`), through the same journal and the same parts. The copy names its object, so nothing
//! has to be read again when the upload goes on. Before the object is made, what came is held against
//! what the copy records.
//!
//! # A stuck upload
//! A target can refuse the parts of one upload for good while it answers that upload's other calls
//! and takes the parts of uploads begun later. A B2 upload id names a storage unit (its
//! `_v<number>_` field); that every part of the upload goes to that unit is our reading of the ids
//! \[untested\]. The part sends of up to 12 uploads at once can fail with "connection aborted" or
//! "connection reset" within milliseconds, on every try and over restarts of the add-on, while
//! their resume (`ListParts`) passes; every journal without a part then names one and the same
//! unit, every journal with parts one of the other units \[measured\]. Resuming such an upload
//! never ends, so a resume does not always go on:
//! - A journal without a part starts over with a new upload, the old one aborted: nothing of it
//!   is lost, and the target places the new one anew.
//! - A journal holds the rounds in a row that reached the parts and landed none
//!   (`crate::journal`, Rounds without progress). One that holds parts starts over after
//!   `MAX_STALLED` such rounds: with `TRIES` and `SETTLE` a round and its wait take about 13
//!   minutes, so an upload that took parts and then stuck is given up after about 40 minutes,
//!   its parts sent again (our own).
//!
//! The rule looks at this upload alone, not at the uploads beside it: when every place holds a
//! stuck upload, nothing else lands to compare with. A round counts only once the target answered
//! its begin or resume, so a line that is down fails there and counts nothing. What B2 answered
//! before it closed the connection is not read (untested: the status of the refusal).
//!
//! What the parts' threads share is the book: the finished parts, the journal and the first
//! failure, under one lock. A part is recorded and the journal written while the lock is held,
//! so two parts that finish together write the journal one after the other, each whole
//! (`bsp_store::atomic`). After a failure no further part starts; those on their way finish or
//! fail, and the first failure is the upload's.
//!
//! The whole object's CRC64NVME follows from the parts' own, in their order
//! (`crate::verify::crc64_of_parts`), so no part has to wait for the one before it.
//!
//! The journal stays when the upload ends, with or without success of a kind a resume mends:
//! the caller removes it once the copy is in the clip's sidecar (`crate::journal::remove`). A
//! crash between the last part and that moment finds the journal with every part and the
//! target without the upload: the object is then checked against the journal, and the file against
//! both, instead of sent again.
//!
//! A file within one part is one `PutObject`. Its journal has nothing to resume and names the object
//! alone, so the next try knows it for its own.
//!
//! # Memory
//! The buffers of the connections (`crate::http::connection`), and one block of up to eight parts for
//! their sums: 2 MiB from an SSD, 32 MiB from a hard disk (`super::file`).

mod book;
mod bytes;
mod resume;

use std::io::Read as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::TargetId;
use bsp_i18n::text;
use bsp_model::ids::ClipId;

use self::book::Book;
use self::bytes::{Bytes, Unread};
use self::resume::{Resuming, Start};
use super::stored::{Stored, room};
use super::summing::{Sum, Summing};
use super::{Lane, PartPlan, Transfer, TransferError, abort_leftovers, is_over, spawn};
use crate::journal::{self, Journal, Opening};
use crate::pace::Watched;
use crate::target::there;
use crate::target::{
    ByteRange, ErrorClass, Guard, ObjectPlan, Piece, PieceDone, Problem, Proof, Recorded,
    RemoteRef, RemoteStat, Session, TargetError, failure_of,
};
use crate::transfer::Backoff;
use crate::verify::{
    FileStamp, Md5, Sent, Verdict, bare_etag, crc64_of_parts, etag_of_parts, judge,
};
use bsp_model::units::ByteSize;

/// One file on its way to a target.
#[derive(Clone, Copy, Debug)]
pub struct FileUpload<'a> {
    /// The clip the file belongs to; the journal names it.
    pub clip: ClipId,
    pub target: &'a TargetId,
    /// The file, unless its bytes come from another target.
    pub path: &'a Path,
    /// The name the object is to have under the target's root (module doc, Under a name of its own).
    pub name: &'a str,
    /// Where the journal of this upload lives (`crate::files::journal_file`).
    pub journal: &'a Path,
    /// The target stores a full-object CRC64NVME (its connection test said so).
    pub checksum: bool,
}

/// A finished upload of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uploaded {
    /// The object with the `ETag` the target reports for it.
    pub remote: RemoteRef,
    /// The file as it was read.
    pub file: FileStamp,
    pub crc64nvme: Option<u64>,
    /// [`Verdict::Verified`] or [`Verdict::Unverified`].
    pub verdict: Verdict,
    /// Parts this call sent, and parts a resumed upload already had.
    pub parts_sent: u32,
    pub parts_kept: u32,
}

/// An upload between its begin and its finish.
struct Run {
    plan: PartPlan,
    session: Session,
    journal: Journal,
    /// The finished parts by rising number.
    parts: Vec<PieceDone>,
    kept: u32,
    proof: Proof,
    /// It goes on with an earlier one: what lies under its name may be its own.
    is_resumed: bool,
}

impl Run {
    /// The whole object's CRC64NVME, where it is sent or is the proof.
    fn crc64nvme(&self) -> Option<u64> {
        let parts = self.parts.iter().map(|part| (part.crc64nvme, part.len));
        // A target that names a file by its checksum alone takes no MD5.
        let is_only = self.parts.iter().all(|part| part.md5.is_none());
        let is_wanted = self.session.checksum || self.proof == Proof::Checksum || is_only;
        crc64_of_parts(parts).filter(|_| is_wanted)
    }

    /// The `ETag` that follows from the parts' MD5s; none where none was made.
    fn etag(&self) -> Option<String> {
        let md5s: Vec<_> = self.parts.iter().map(|part| part.md5).collect();
        etag_of_parts(&md5s, self.session.upload_id.is_none())
    }
}

/// The uploads of a transfer: this module's half of what a [`Transfer`] does.
pub(super) struct Uploading<'t, 'a>(pub(super) &'t Transfer<'a>);

impl<'a> std::ops::Deref for Uploading<'_, 'a> {
    type Target = Transfer<'a>;

    fn deref(&self) -> &Transfer<'a> {
        self.0
    }
}

impl Uploading<'_, '_> {
    /// Uploads one file (module doc, One file); [`Problem::Taken`] when somebody else took the name
    /// it had chosen.
    pub(super) fn upload_file(&self, upload: &FileUpload<'_>) -> Result<Uploaded, TransferError> {
        let file = Bytes::of(upload, self.stored)?;
        let stamp = file.stamp()?;
        let mut backoff = self.backoff();
        let (mut run, before) = match self.start(upload, stamp, &mut backoff)? {
            Start::Run(run) => (*run, None),
            Start::Finished(run, uploaded) => (*run, Some(uploaded)),
        };
        self.progress.begin(run.parts.iter().map(|part| part.len).sum(), stamp.size.as_bytes());
        let held = run.parts.len();
        let sent = self.send_parts(upload, &file, stamp, &mut run);
        if let Err(error) = &sent
            && ran_out_of_tries(error)
            && run.parts.len() == held
        {
            note_stalled(upload, &mut run);
        }
        let finished = sent.and_then(|()| {
            before.map_or_else(|| self.finish(upload, stamp, &mut run, &mut backoff), Ok)
        });
        if let Err(error) = &finished
            && gives_up(error)
        {
            self.give_up(upload, &run, &mut backoff);
        }
        finished
    }

    /// Picks up the journal's upload or begins a new one (module doc, One file, step 1).
    fn start(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        backoff: &mut Backoff,
    ) -> Result<Start, TransferError> {
        if let Some(journal) = Journal::load(upload.journal) {
            if let Some(start) = Resuming(self).resume(upload, stamp, journal, backoff)? {
                return Ok(start);
            }
            journal::remove(upload.journal)
                .map_err(TransferError::file(text!("file.remove_journal")))?;
        }
        let part_size = self.part_size.as_bytes();
        let cut = |stored: Stored<'_>| stored.cut(part_size);
        let plan = self.stored.map_or_else(|| PartPlan::cut(stamp.size, part_size), cut);
        let proof = self.proof_of(&plan);
        // Of a move of many clips the sweep of the day finds what is left.
        if !plan.is_single() && self.stored.is_none() {
            self.abort_strays(upload, backoff)?;
        }
        let free = || self.target.free_name(upload.name);
        let object = self.attempt_on_lane(backoff, text!("call.objects"), free)?;
        let object = object_plan(upload, object, &plan);
        let session = self
            .attempt_on_lane(backoff, text!("call.begin"), || self.target.begin(&object, None))?;
        let journal = Journal::open(Opening {
            clip: upload.clip,
            target: upload.target.clone(),
            name: upload.name.to_owned(),
            object: session.object.clone(),
            upload_id: session.upload_id.clone(),
            part_size: plan.part_size().as_bytes(),
            file: stamp,
            started: self.pace.clock.wall_now(),
            checksum: upload.checksum,
            proof,
        });
        journal.save(upload.journal).map_err(TransferError::file(text!("file.write_journal")))?;
        let parts = Vec::new();
        let run = Run { plan, session, journal, parts, kept: 0, proof, is_resumed: false };
        Ok(Start::Run(Box::new(run)))
    }

    /// What proves the parts of `plan`. One piece alone goes with its sums: they cost it little, and
    /// the target refuses it before there is an object.
    fn proof_of(&self, plan: &PartPlan) -> Proof {
        match self.stored {
            Some(stored) => stored.proof(plan, self.target),
            None if plan.is_single() => Proof::Ahead,
            None => self.target.proof(),
        }
    }

    /// Aborts what is unfinished of this upload's object and nobody goes on with
    /// (`super::leftovers`). A target that cannot list them keeps them until they expire there.
    fn abort_strays(
        &self,
        upload: &FileUpload<'_>,
        backoff: &mut Backoff,
    ) -> Result<(), TransferError> {
        let now = self.pace.clock.wall_now();
        let sweep =
            || abort_leftovers(self.target, Some(upload.name), &|other| is_over(other, now));
        match self.attempt_on_lane(backoff, text!("call.sweep"), sweep) {
            Err(TransferError::Target(error)) if error.is(Problem::Unsupported) => Ok(()),
            other => other.map(|_aborted| ()),
        }
    }

    /// Sends the parts the run does not have yet, side by side, and sums up what has to be (module
    /// doc, Side by side; Sums; One file, steps 2 and 3).
    fn send_parts(
        &self,
        upload: &FileUpload<'_>,
        bytes: &Bytes<'_>,
        stamp: FileStamp,
        run: &mut Run,
    ) -> Result<(), TransferError> {
        let (session, is_resumed) = (&run.session, run.is_resumed);
        let is_held = AtomicBool::new(false);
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
        let book = Book::new(upload.journal, &mut run.parts, &mut run.journal, self.lanes.cap());
        let is_over = || book.failed();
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
                is_crc: !is_ahead || upload.checksum,
                is_over: &is_over,
            };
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
                self.send_part(&sending, &book, only);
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
                for number in missing {
                    let Some(lane) = self.lane(book) else { break };
                    book.sends(number);
                    let send = move || {
                        self.lanes.entered();
                        self.send_part(sending, book, number);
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

    /// Sends part `number` on the lane its caller holds and records it, or notes why it did not go.
    fn send_part(&self, sending: &Sending<'_>, book: &Book<'_>, number: u32) {
        let sum = if sending.proof == Proof::Ahead {
            // None: the upload ended.
            let Some(sum) = book.sum_of(number) else { return };
            sum
        } else {
            Sum::default()
        };
        let Some(range) = sending.plan.part(number) else {
            return book.fail(TransferError::FileChanged);
        };
        let seed = self.pace.clock.now().as_hns().cast_unsigned() ^ u64::from(number);
        let mut backoff = Backoff::new(seed);
        let mut unread = None;
        let mut may_be_there = sending.is_resumed;
        let mut is_own = true;
        let sent = self.attempt(&mut backoff, text!("call.part"), || {
            // The name of a whole object.
            if sending.session.upload_id.is_none() {
                let looks = may_be_there || self.target.guard() == Guard::Versions;
                let found =
                    if looks { self.lying(sending.session, (range.len, sum))? } else { None };
                match found {
                    Some(own) if may_be_there => {
                        is_own = false;
                        return Ok(own);
                    }
                    Some(_) => return Err(TargetError::taken(text!("call.object"))),
                    None => may_be_there = true,
                }
            }
            let (sent, failed) = self.send_once(sending, (number, range), sum);
            unread = failed;
            sent
        });
        match (sent, unread) {
            (Ok(done), _) => {
                let is_whole = is_own && sending.session.upload_id.is_none();
                let made = is_whole.then(|| made_of(sending.session, &done));
                book.record(done, made);
            }
            // What does not read says so itself, unless the upload was stopped.
            (Err(error), Some(unread)) if !matches!(error, TransferError::Stopped) => {
                book.fail(unread.into());
            }
            (Err(error), _) => book.fail(error),
        }
    }

    /// One try of a part; with it why its bytes could not be read, if it was that.
    fn send_once(
        &self,
        sending: &Sending<'_>,
        (number, range): (u32, ByteRange),
        sum: Sum,
    ) -> (Result<PieceDone, TargetError>, Option<Unread>) {
        let is_passing = sending.proof == Proof::Passing;
        if is_passing && sending.is_held.load(Ordering::Relaxed) {
            return self.send_held(sending, (number, range));
        }
        let mut passing = match sending.bytes.part(range, sending.proof == Proof::Checksum) {
            Ok(passing) => passing,
            Err(error) => return (Err(error.clone()), Some(Unread::Copy(error))),
        };
        let mut body = Watched::new(&mut passing, self.pace, self.progress);
        let Sum { md5, crc64nvme } = sum;
        let piece = Piece { number, len: range.len, md5, crc64nvme, body: &mut body };
        let sent = self.target.send(sending.session, piece);
        let passed = body.passed();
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
            (sent, _) => sent.and_then(|done| held_against(done, own)),
        };
        if sent.is_err() {
            self.progress.take_back(passed);
        }
        match sent {
            // It may want the MD5 ahead (`super::stored`, Sums).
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

    /// The same with the part in memory, so its MD5 goes ahead of it.
    fn send_held(
        &self,
        sending: &Sending<'_>,
        (number, range): (u32, ByteRange),
    ) -> (Result<PieceDone, TargetError>, Option<Unread>) {
        let Some(_room) = room(self.pace.wait) else {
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
        let mut body = Watched::new(held.as_slice(), self.pace, self.progress);
        let piece = Piece { number, len: range.len, md5, crc64nvme: None, body: &mut body };
        let sent = self.target.send(sending.session, piece);
        if sent.is_err() {
            self.progress.take_back(body.passed());
        }
        (sent.map(|done| PieceDone { crc64nvme, ..done }), None)
    }

    /// Makes the object and holds it against what was sent (module doc, One file, step 4).
    fn finish(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        run: &mut Run,
        backoff: &mut Backoff,
    ) -> Result<Uploaded, TransferError> {
        if let Some(stored) = self.stored {
            stored.holds(&run.parts)?;
        }
        // A session the target began without checksums is proven by size and ETag alone.
        let crc64nvme = run.crc64nvme();
        let sent_too = crc64nvme.filter(|_| run.session.checksum);
        let mut tries = 0;
        let finished = self.attempt_on_lane(backoff, text!("call.finish"), || {
            tries += 1;
            self.target.finish(&run.session, &run.parts, sent_too)
        });
        let (remote, may_be_anothers) = match finished {
            Ok(remote) => {
                if run.session.upload_id.is_some() {
                    note_made(upload, run, made_as(&remote, stamp.size));
                }
                (remote, false)
            }
            // An earlier try finished it and its answer was lost; the object decides.
            Err(TransferError::Target(error))
                if error.is(Problem::Missing) || tries > 1 && error.is(Problem::Taken) =>
            {
                (RemoteRef::named(run.session.object.clone()), true)
            }
            Err(error) => return Err(error),
        };
        let asked = self.attempt_on_lane(backoff, text!("call.ask"), || self.target.stat(&remote));
        let stat = match asked {
            Err(TransferError::Target(error)) if error.is(Problem::Replaced) => {
                // It was made, and another one came right after and has the name.
                return Err(TargetError::taken(text!("call.ask")).into());
            }
            asked => asked?,
        };
        let sent = Sent { size: stamp.size, etag: run.etag(), crc64nvme };
        let verdict = judge(&sent, &stat);
        if may_be_anothers && verdict != Verdict::Verified {
            return Err(TargetError::taken(text!("call.finish")).into());
        }
        if let Verdict::Wrong(mismatch) = verdict {
            // As the target has it: it goes as that.
            for own in run.journal.made.iter_mut().filter(|own| own.object == remote.object) {
                own.stat.size = stat.size;
            }
            return Err(TransferError::WrongCopy(mismatch));
        }
        let parts = run.plan.count();
        tracing::info!(
            "Clip {}: {} uploaded in {parts} parts ({} sent now), {verdict:?}.",
            upload.clip,
            stamp.size,
            parts.saturating_sub(run.kept)
        );
        Ok(Uploaded {
            remote: RemoteRef { etag: Some(stat.etag), version: stat.version, ..remote },
            file: stamp,
            crc64nvme: stat.crc64nvme.filter(|_| crc64nvme.is_some()),
            verdict,
            parts_sent: parts.saturating_sub(run.kept),
            parts_kept: run.kept,
        })
    }

    /// The whole object under the name of `session`, when it is what is sent there: `len` bytes with
    /// `sum`. `None` when none is there; [`Problem::Taken`] when it is another one.
    pub(super) fn lying(
        &self,
        session: &Session,
        (len, sum): (u64, Sum),
    ) -> Result<Option<PieceDone>, TargetError> {
        let Some(now) = there(self.target, &session.object)? else { return Ok(None) };
        if session.over.as_ref().is_some_and(|over| over.matches(&now)) {
            return Ok(None);
        }
        let Sum { md5, crc64nvme } = sum;
        let is_same = now.size.as_bytes() == len
            && (md5.is_some_and(|md5| bare_etag(&now.etag) == md5.to_string())
                || crc64nvme.is_some() && crc64nvme == now.crc64nvme);
        if !is_same {
            return Err(TargetError::taken(text!("call.object")));
        }
        let (etag, version) = (now.etag, now.version);
        Ok(Some(PieceDone { number: 1, len, md5, etag, crc64nvme, version }))
    }

    /// Deletes what the upload of `journal` made and nobody will name (`crate::journal`, What it made),
    /// the last first. Best effort.
    pub(super) fn take_all_back(&self, journal: &Journal) {
        for own in journal.made.iter().rev() {
            if let Err(error) = self.target.delete(own)
                && !error.is(Problem::Missing)
            {
                tracing::warn!("An object nobody names stays on the target: {error}");
            }
        }
    }

    /// Takes back what an upload that is given up made, aborts it and removes its journal, so the next
    /// try starts fresh. All of it is best effort: an upload that stays is aborted by the sweep.
    fn give_up(&self, upload: &FileUpload<'_>, run: &Run, backoff: &mut Backoff) {
        self.take_all_back(&run.journal);
        if let Err(error) = self.abort(&run.session, backoff) {
            tracing::warn!(
                "An unfinished upload of clip {} stays on the target: {error}",
                upload.clip
            );
        }
        if let Err(error) = journal::remove(upload.journal) {
            tracing::warn!("The journal of clip {} could not be removed: {error}", upload.clip);
        }
    }

    /// Aborts `session` at the target; an upload the target no longer knows is aborted.
    pub(super) fn abort(
        &self,
        session: &Session,
        backoff: &mut Backoff,
    ) -> Result<(), TransferError> {
        if session.upload_id.is_none() {
            return Ok(());
        }
        match self.attempt_on_lane(backoff, text!("call.abort"), || self.target.abort(session)) {
            Err(TransferError::Target(error)) if error.is(Problem::Missing) => Ok(()),
            other => other,
        }
    }
}

/// What the threads of a file's parts send.
struct Sending<'a> {
    bytes: &'a Bytes<'a>,
    plan: PartPlan,
    session: &'a Session,
    proof: Proof,
    /// As [`Run::is_resumed`].
    is_resumed: bool,
    /// The target wants the MD5 ahead of a part (`super::stored`, Sums).
    is_held: AtomicBool,
}

/// What the target says of a part, held against the sums of what went.
fn held_against(done: PieceDone, own: Sum) -> Result<PieceDone, TargetError> {
    let is_other = |came: u64| own.crc64nvme.is_some_and(|own| own != came);
    let came = Md5::from_hex(&bare_etag(&done.etag));
    if done.crc64nvme.is_some_and(is_other)
        || own.md5.zip(came).is_some_and(|(own, came)| own != came)
    {
        let why = text!("s3.damaged");
        return Err(TargetError::of_call(Problem::Damaged, text!("call.part"), why));
    }
    let (md5, crc64nvme) = (own.md5.or(done.md5), own.crc64nvme.or(done.crc64nvme));
    Ok(PieceDone { md5, crc64nvme, ..done })
}

/// The object `remote` of `size` that an upload just made, as the target's answer named it.
fn made_as(remote: &RemoteRef, size: ByteSize) -> Recorded {
    let (etag, version) = (remote.etag.clone().unwrap_or_default(), remote.version.clone());
    Recorded {
        object: remote.object.clone(),
        stat: RemoteStat { size, etag, crc64nvme: None, version },
    }
}

/// The object of the one piece `done`, as the target's answer to it named it.
fn made_of(session: &Session, done: &PieceDone) -> Recorded {
    let (object, etag) = (session.object.clone(), Some(done.etag.clone()));
    let remote = RemoteRef { object, etag, version: done.version.clone() };
    made_as(&remote, ByteSize::from_bytes(done.len))
}

/// Writes down the object `own` that the upload just made (`crate::journal`, What it made).
fn note_made(upload: &FileUpload<'_>, run: &mut Run, own: Recorded) {
    run.journal.made.push(own);
    if let Err(error) = run.journal.save(upload.journal) {
        tracing::warn!("The journal of clip {} could not be written: {error}", upload.clip);
    }
}

/// A round that reached the parts landed none (module doc, A stuck upload): the journal
/// counts it for the next resume.
fn note_stalled(upload: &FileUpload<'_>, run: &mut Run) {
    if run.session.upload_id.is_none() {
        return;
    }
    let journal = &mut run.journal;
    journal.stalled = journal.stalled.saturating_add(1);
    tracing::warn!(
        "The upload of clip {} landed no part this round ({} in a row, upload {}).",
        upload.clip,
        journal.stalled,
        journal.upload_id.as_deref().unwrap_or("-")
    );
    if let Err(error) = journal.save(upload.journal) {
        tracing::warn!("The journal of clip {} could not be written: {error}", upload.clip);
    }
}

/// Whether `error` is a call's last try of a failure that may pass (`super::retry`, Giving
/// up), not a stop or a failure of another class.
fn ran_out_of_tries(error: &TransferError) -> bool {
    matches!(error, TransferError::Target(error) if error.class() == ErrorClass::Later)
}

/// Whether an upload that ended with `error` is given up at the target: the object will not
/// be made from it. A stop, a failure the user mends (refused keys) and one that may pass
/// (a call out of its tries) leave it for the resume; a journal older than
/// `crate::journal::MAX_AGE` is not resumed, and its upload is aborted then.
fn gives_up(error: &TransferError) -> bool {
    match error {
        TransferError::Target(error) | TransferError::Source(error) => {
            error.class() == ErrorClass::Clip
        }
        TransferError::FileChanged | TransferError::WrongCopy(_) => true,
        TransferError::File { .. } | TransferError::Stopped => false,
    }
}

/// The upload of `upload` as `object`, a full name.
fn object_plan(upload: &FileUpload<'_>, object: String, plan: &PartPlan) -> ObjectPlan {
    ObjectPlan {
        name: object,
        is_full_name: true,
        size: plan.size(),
        part_size: plan.part_size(),
        checksum: upload.checksum,
        over: None,
    }
}

#[cfg(test)]
mod tests;
