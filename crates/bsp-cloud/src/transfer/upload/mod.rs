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
//!    of its object (`super::leftovers`).
//! 2. sends the missing parts side by side (below, Side by side). The journal is written when
//!    the upload begins and after every part, in the order the parts finish.
//! 3. stamps the file again: a file that changed meanwhile is no copy; the upload is aborted.
//! 4. finishes the upload with the parts in their order and asks the target what it holds
//!    (`crate::verify`). A copy that is not what was sent is an error; an unverified one is
//!    returned as such.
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
//! A file within one part is one `PutObject`: nothing to resume, so it has no journal.
//!
//! # Memory
//! The buffers of the connections (`crate::http::connection`), and one block of up to eight parts for
//! their sums: 2 MiB from an SSD, 32 MiB from a hard disk (`super::file`).

mod book;

use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use crate::TargetId;
use bsp_i18n::text;
use bsp_model::ids::ClipId;

use self::book::Book;
use super::file::Source;
use super::summing::{Sum, Summing, unread_as};
use super::{Lane, PartPlan, Transfer, TransferError, abort_leftovers, spawn};
use crate::journal::{self, Journal, MAX_STALLED, Opening};
use crate::pace::Watched;
use crate::target::{
    ByteRange, ErrorClass, ObjectPlan, Piece, PieceDone, Problem, Proof, RemoteRef, Resume,
    Session, TargetError,
};
use crate::transfer::Backoff;
use crate::verify::{FileStamp, Sent, Verdict, crc64_of_parts, etag_of_parts, judge};

/// One file on its way to a target.
#[derive(Clone, Copy, Debug)]
pub struct FileUpload<'a> {
    /// The clip the file belongs to; the journal names it.
    pub clip: ClipId,
    pub target: &'a TargetId,
    pub path: &'a Path,
    /// The object's name under the target's root.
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
    /// `None` for a file that goes up as one piece.
    journal: Option<Journal>,
    /// The finished parts by rising number.
    parts: Vec<PieceDone>,
    kept: u32,
    proof: Proof,
}

impl Run {
    /// The whole object's CRC64NVME, where it is sent or is the proof.
    fn crc64nvme(&self) -> Option<u64> {
        let parts = self.parts.iter().map(|part| (part.crc64nvme, part.len));
        crc64_of_parts(parts).filter(|_| self.session.checksum || self.proof == Proof::Checksum)
    }

    /// The `ETag` that follows from the parts' MD5s; none where none was made.
    fn etag(&self) -> Option<String> {
        let md5s: Vec<_> = self.parts.iter().map(|part| part.md5).collect();
        etag_of_parts(&md5s, self.session.upload_id.is_none())
    }
}

/// What the look at the journal led to.
enum Start {
    Run(Box<Run>),
    /// The journal's upload was finished before; the object is there. The run has every part.
    Finished(Box<Run>, Uploaded),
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
    /// Uploads one file (module doc, One file).
    pub(super) fn upload_file(&self, upload: &FileUpload<'_>) -> Result<Uploaded, TransferError> {
        let file = Source::open(upload.path).map_err(TransferError::file(text!("file.open")))?;
        let stamp = file.stamp().map_err(TransferError::file(text!("file.stamp")))?;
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
            before.map_or_else(|| self.finish(upload, stamp, &run, &mut backoff), Ok)
        });
        if let Err(error) = &finished
            && gives_up(error)
        {
            self.give_up(upload, &run.session, &mut backoff);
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
            if let Some(start) = self.resume(upload, stamp, journal, backoff)? {
                return Ok(start);
            }
            journal::remove(upload.journal)
                .map_err(TransferError::file(text!("file.remove_journal")))?;
        }
        let plan = PartPlan::cut(stamp.size, self.part_size.as_bytes());
        let proof = self.proof_of(&plan);
        let object = object_plan(upload, &plan);
        if !plan.is_single() {
            self.abort_strays(upload, backoff)?;
        }
        let session = self
            .attempt_on_lane(backoff, text!("call.begin"), || self.target.begin(&object, None))?;
        let journal = session.upload_id.is_some().then(|| {
            Journal::open(Opening {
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
            })
        });
        if let Some(journal) = &journal {
            journal
                .save(upload.journal)
                .map_err(TransferError::file(text!("file.write_journal")))?;
        }
        Ok(Start::Run(Box::new(Run { plan, session, journal, parts: Vec::new(), kept: 0, proof })))
    }

    /// What proves the parts of `plan`. One piece alone goes with its sums: they cost it little, and
    /// the target refuses it before there is an object.
    fn proof_of(&self, plan: &PartPlan) -> Proof {
        if plan.is_single() { Proof::Ahead } else { self.target.proof() }
    }

    /// Aborts what is unfinished of this upload's object: uploads whose journal was lost
    /// (`super::leftovers`). No journal names one of them, since this upload starts fresh. A
    /// target that cannot list them keeps them until they expire there.
    fn abort_strays(
        &self,
        upload: &FileUpload<'_>,
        backoff: &mut Backoff,
    ) -> Result<(), TransferError> {
        let sweep = || abort_leftovers(self.target, Some(upload.name), &BTreeSet::new());
        match self.attempt_on_lane(backoff, text!("call.sweep"), sweep) {
            Err(TransferError::Target(error)) if error.is(Problem::Unsupported) => Ok(()),
            other => other.map(|_aborted| ()),
        }
    }

    /// The journal's upload, when it may go on; `None` when the upload starts over. An upload
    /// that may not go on is aborted at the target first.
    fn resume(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        journal: Journal,
        backoff: &mut Backoff,
    ) -> Result<Option<Start>, TransferError> {
        let Some(upload_id) = journal.upload_id.clone() else {
            return Ok(None);
        };
        let stale = Session {
            object: journal.object.clone(),
            upload_id: Some(upload_id.clone()),
            held: Vec::new(),
            checksum: journal.checksum,
            clip: None,
        };
        let now = self.pace.clock.wall_now();
        let plan = PartPlan::with_part_size(stamp.size, journal.part_size)
            .filter(|_| journal.describes(upload.target, upload.name, stamp, now))
            .filter(|_| journal.checksum == upload.checksum)
            // Its parts carry the sums of that proof.
            .filter(|plan| journal.proof == self.proof_of(plan));
        let Some(plan) = plan else {
            tracing::info!(
                "The upload of clip {} starts over: its file or its journal changed.",
                upload.clip
            );
            self.abort(&stale, backoff)?;
            return Ok(None);
        };
        // Module doc, A stuck upload.
        let stuck = if journal.parts.is_empty() {
            Some("none of its parts landed".to_owned())
        } else if journal.stalled >= MAX_STALLED {
            Some(format!("{} rounds in a row landed no part", journal.stalled))
        } else {
            None
        };
        if let Some(why) = stuck {
            tracing::info!(
                "The upload of clip {} starts over with a new upload: {why} (upload {upload_id}).",
                upload.clip
            );
            self.abort(&stale, backoff)?;
            return Ok(None);
        }
        let object = object_plan(upload, &plan);
        let resume = Resume { upload_id };
        let begun = self.attempt_on_lane(backoff, text!("call.resume"), || {
            self.target.begin(&object, Some(&resume))
        });
        let session = match begun {
            Ok(session) => session,
            Err(TransferError::Target(error)) if error.is(Problem::Missing) => {
                return self.finished_before(upload, stamp, plan, journal, backoff);
            }
            Err(error) => return Err(error),
        };
        if !journal.agrees_with(&session.held) {
            tracing::info!(
                "The upload of clip {} starts over: the target holds other parts than its journal.",
                upload.clip
            );
            self.abort(&session, backoff)?;
            return Ok(None);
        }
        let kept = u32::try_from(journal.parts.len()).unwrap_or(u32::MAX);
        let proof = self.proof_of(&plan);
        let is_summed = session.checksum || proof == Proof::Checksum;
        if is_summed && journal.parts.iter().any(|part| part.crc64nvme.is_none()) {
            tracing::info!(
                "The upload of clip {} starts over: its journal lacks a part's checksum.",
                upload.clip
            );
            self.abort(&session, backoff)?;
            return Ok(None);
        }
        tracing::info!(
            "The upload of clip {} goes on with {kept} of {} parts done.",
            upload.clip,
            plan.count()
        );
        let parts = journal.parts.clone();
        let journal = Some(journal);
        Ok(Some(Start::Run(Box::new(Run { plan, session, journal, parts, kept, proof }))))
    }

    /// A journal with every part whose upload the target no longer knows: the upload was
    /// finished and the journal outlived it (module doc). The object is held against the
    /// journal's parts; anything but a copy of them starts the upload over.
    fn finished_before(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        plan: PartPlan,
        journal: Journal,
        backoff: &mut Backoff,
    ) -> Result<Option<Start>, TransferError> {
        let whole = u32::try_from(journal.parts.len()).is_ok_and(|parts| parts == plan.count());
        if !whole {
            return Ok(None);
        }
        let remote = RemoteRef::named(journal.object.clone());
        let asked = self.attempt_on_lane(backoff, text!("call.ask"), || self.target.stat(&remote));
        let stat = match asked {
            Ok(stat) => stat,
            Err(TransferError::Target(error)) if error.is(Problem::Missing) => return Ok(None),
            Err(error) => return Err(error),
        };
        let session = Session {
            object: journal.object.clone(),
            upload_id: journal.upload_id.clone(),
            held: Vec::new(),
            checksum: journal.checksum,
            clip: None,
        };
        let (parts, proof) = (journal.parts.clone(), journal.proof);
        let run = Run { plan, session, journal: Some(journal), parts, kept: plan.count(), proof };
        let crc64nvme = run.crc64nvme();
        let verdict = judge(&Sent { size: stamp.size, etag: run.etag(), crc64nvme }, &stat);
        if matches!(verdict, Verdict::Wrong(_)) {
            return Ok(None);
        }
        tracing::info!(
            "The upload of clip {} was finished before; its object is on the target.",
            upload.clip
        );
        let uploaded = Uploaded {
            remote: RemoteRef { object: remote.object, etag: Some(stat.etag) },
            file: stamp,
            crc64nvme,
            verdict,
            parts_sent: 0,
            parts_kept: plan.count(),
        };
        Ok(Some(Start::Finished(Box::new(run), uploaded)))
    }

    /// Sends the parts the run does not have yet, side by side, and sums up what has to be (module
    /// doc, Side by side; Sums; One file, steps 2 and 3).
    fn send_parts(
        &self,
        upload: &FileUpload<'_>,
        file: &Source,
        stamp: FileStamp,
        run: &mut Run,
    ) -> Result<(), TransferError> {
        let sending = Sending { file, plan: run.plan, session: &run.session, proof: run.proof };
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
        let sent = self.attempt(&mut backoff, text!("call.part"), || {
            let (sent, failed) = self.send_once(sending, (number, range), sum);
            unread = failed;
            sent
        });
        match (sent, unread) {
            (Ok(done), _) => book.record(done),
            // A file that does not read says so itself.
            (Err(_), Some(error)) => book.fail(unread_as(error)),
            (Err(error), None) => book.fail(error),
        }
    }

    /// One try of a part; with it why the file could not be read, if it was that.
    fn send_once(
        &self,
        sending: &Sending<'_>,
        (number, range): (u32, ByteRange),
        sum: Sum,
    ) -> (Result<PieceDone, TargetError>, Option<io::Error>) {
        let ByteRange { start, len } = range;
        let is_after = sending.proof == Proof::Checksum;
        let bytes = sending.file.body((start, start + len), is_after);
        let mut body = Watched::new(bytes, self.pace, self.progress);
        let Sum { md5, crc64nvme } = sum;
        let piece = Piece { number, len, md5, crc64nvme, body: &mut body };
        let sent = self.target.send(sending.session, piece);
        let passed = body.passed();
        let mut bytes = body.into_inner();
        let sent = sent.and_then(|done| match bytes.crc64nvme() {
            // What the target says it got is not what went.
            Some(own) if done.crc64nvme.is_some_and(|came| came != own) => {
                let why = text!("s3.damaged");
                Err(TargetError::of_call(Problem::Damaged, text!("call.part"), why))
            }
            Some(own) => Ok(PieceDone { crc64nvme: Some(own), ..done }),
            None => Ok(done),
        });
        if sent.is_err() {
            self.progress.take_back(passed);
        }
        (sent, bytes.failed())
    }

    /// Makes the object and holds it against what was sent (module doc, One file, step 4).
    fn finish(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        run: &Run,
        backoff: &mut Backoff,
    ) -> Result<Uploaded, TransferError> {
        // A session the target began without checksums is proven by size and ETag alone.
        let crc64nvme = run.crc64nvme();
        let sent_too = crc64nvme.filter(|_| run.session.checksum);
        let finished = self.attempt_on_lane(backoff, text!("call.finish"), || {
            self.target.finish(&run.session, &run.parts, sent_too)
        });
        let remote = match finished {
            Ok(remote) => remote,
            // An earlier try finished it and its answer was lost; the object decides.
            Err(TransferError::Target(error)) if error.is(Problem::Missing) => {
                RemoteRef::named(run.session.object.clone())
            }
            Err(error) => return Err(error),
        };
        let stat =
            self.attempt_on_lane(backoff, text!("call.ask"), || self.target.stat(&remote))?;
        let sent = Sent { size: stamp.size, etag: run.etag(), crc64nvme };
        let verdict = judge(&sent, &stat);
        if let Verdict::Wrong(mismatch) = verdict {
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
            remote: RemoteRef { object: remote.object, etag: Some(stat.etag) },
            file: stamp,
            crc64nvme: stat.crc64nvme.filter(|_| crc64nvme.is_some()),
            verdict,
            parts_sent: parts.saturating_sub(run.kept),
            parts_kept: run.kept,
        })
    }

    /// Aborts an upload that will not be finished and removes its journal, so the next try
    /// starts fresh. Both are best effort: an upload that stays is aborted by the sweep.
    fn give_up(&self, upload: &FileUpload<'_>, session: &Session, backoff: &mut Backoff) {
        if let Err(error) = self.abort(session, backoff) {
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
    file: &'a Source,
    plan: PartPlan,
    session: &'a Session,
    proof: Proof,
}

/// A round that reached the parts landed none (module doc, A stuck upload): the journal
/// counts it for the next resume.
fn note_stalled(upload: &FileUpload<'_>, run: &mut Run) {
    let Some(journal) = run.journal.as_mut() else { return };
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
        TransferError::Target(error) => error.class() == ErrorClass::Clip,
        TransferError::FileChanged | TransferError::WrongCopy(_) => true,
        TransferError::File { .. } | TransferError::Stopped => false,
    }
}

fn object_plan(upload: &FileUpload<'_>, plan: &PartPlan) -> ObjectPlan {
    ObjectPlan {
        name: upload.name.to_owned(),
        is_full_name: false,
        size: plan.size(),
        part_size: plan.part_size(),
        checksum: upload.checksum,
        clip: Some(upload.clip),
    }
}

#[cfg(test)]
mod tests;
