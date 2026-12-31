//! The upload of one file (`docs/architecture.md`, Cloud, The upload, safe against a crash); a clip
//! with what lies beside it is `super::clip`'s.
//!
//! # One file
//! [`Transfer::upload_file`]:
//! 1. stamps the file (length, modified time) and looks for a journal. A journal that still
//!    describes this upload is picked up when the target holds its parts as it recorded them;
//!    the upload goes on with exactly the parts the journal lacks, wherever the gaps are. Any
//!    other journal is aborted at the target and removed, and the upload starts over
//!    (`crate::journal`, Resume). An upload that starts fresh takes a name of its own
//!    ([`crate::Target::free_name`]).
//! 2. sends the missing parts side by side (below, Side by side). The journal is written when
//!    the upload begins and after every part, in the order the parts finish.
//! 3. stamps the file again: a file that changed meanwhile is no copy; the upload is aborted.
//! 4. finishes the upload with the parts in their order and asks the target what it holds
//!    (`crate::verify`). A copy that is not what was sent is an error; an unverified one is returned as
//!    such.
//!
//! An upload that is given up is aborted, and no more than that: an object that is whole stays
//! (`crate::journal`, What it leaves).
//!
//! # Under a name of its own
//! In a bucket the name was given once (`crate::target`, A name that is given once), so what lies there is
//! this upload's. When the last answer was lost, the object is asked for, and only one that is not there or
//! not whole goes again.
//!
//! In a folder on a share somebody else may take the name before the file has it (`crate::target`, A name
//! that is taken). What is there stays and the caller starts over under another name (`super::clip`). So
//! does an upload whose last answer was lost: what is there may be its own file, and may as well be another
//! PC's of the same clip (`crate::journal`, Whose the object is).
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
//! A part whose connection is far slower than the others goes a second time at the end (`sending`).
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
//! has to be read again when the upload goes on.
//!
//! # A video that has to be a certain one
//! Before the object is made, and before one that was made earlier counts, the parts are held against the
//! sums of the copy the video has to be of ([`Transfer::like`]). The journal names that copy too, so an
//! upload goes on only for the same one.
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
//! - A journal holds the rounds in a row that reached the parts and landed none, also those that had
//!   every part before and could not finish (`crate::journal`, Rounds without progress). One that
//!   holds parts starts over after `MAX_STALLED` such rounds: with `TRIES` and `SETTLE` a round and
//!   its wait take about 13 minutes, so an upload that took parts and then stuck is given up after
//!   about 40 minutes, its parts sent again (our own).
//!
//! The rule looks at this upload alone, not at the uploads beside it: when every place holds a
//! stuck upload, nothing else lands to compare with. A round counts only once the target answered
//! its begin or resume, so a line that is down fails there and counts nothing. What B2 answered
//! before it closed the connection is not read (untested: the status of the refusal).
//!
//! What the parts' threads share is the book: the finished parts, the journal and the first
//! failure, under one lock. A part is recorded and the journal written while the lock is held,
//! so two parts that finish together write the journal one after the other, each whole
//! (`bsp_store::atomic`). After a failure no further part starts and none is tried again; those on their
//! way go on to their end, for the resume, unless the upload is given up: then they end at once. The
//! first failure is the upload's.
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
mod sending;
mod twice;

use std::path::Path;

use crate::{CloudCopy, TargetId};
use bsp_i18n::text;
use bsp_model::ids::ClipId;

use self::bytes::Bytes;
use self::resume::{Resuming, Start};
use super::stored::{cut_of, holds};
use super::{PartPlan, Transfer, TransferError};
use crate::journal::{self, Journal, Opening};
use crate::target::{
    ErrorClass, ObjectPlan, PieceDone, Problem, Proof, RemoteRef, Session, TargetError,
};
use crate::transfer::Backoff;
use crate::verify::{FileStamp, Mismatch, Sent, Verdict, crc64_of_parts, etag_of_parts, judge};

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
    /// It goes on with an earlier one, whose last answer may have been lost.
    is_resumed: bool,
}

impl Run {
    /// The whole object's CRC64NVME, where it is sent or is the proof, also of a target that proves by
    /// `target` and got the MD5s ahead for the copy the video has to be like.
    fn crc64nvme(&self, target: Proof) -> Option<u64> {
        let parts = self.parts.iter().map(|part| (part.crc64nvme, part.len));
        // A target that names a file by its checksum alone takes no MD5.
        let is_only = self.parts.iter().all(|part| part.md5.is_none());
        let is_kept = [self.proof, target].contains(&Proof::Checksum);
        let is_wanted = self.session.checksum || is_kept || is_only;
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
        // Also of an upload that was finished before: the program may have ended before this look.
        let sent = sent.and_then(|()| self.like.map_or(Ok(()), |copy| holds(copy, &run.parts)));
        let finished = sent.and_then(|()| {
            before.map_or_else(|| self.finish(upload, stamp, &mut run, &mut backoff), Ok)
        });
        if let Err(error) = &finished {
            if gives_up(error) {
                self.give_up(upload, &run, &mut backoff);
            } else if ran_out_of_tries(error) && run.parts.len() == held {
                note_stalled(upload, &mut run);
            }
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
        let plan = match self.like {
            Some(copy) if copy.size != stamp.size => {
                return Err(TransferError::OtherVideo(Mismatch::Size));
            }
            Some(copy) => {
                cut_of(copy, part_size).ok_or(TransferError::OtherVideo(Mismatch::Etag))?
            }
            None => PartPlan::cut(stamp.size, part_size),
        };
        let proof = self.proof_of(&plan);
        let free = || self.target.free_name(upload.name);
        let object = self.attempt_on_lane(backoff, text!("call.objects"), free)?;
        let object = object_plan(upload, object, &plan);
        let session = self
            .attempt_on_lane(backoff, text!("call.begin"), || self.target.begin(&object, None))?;
        let journal = Journal::open(Opening {
            clip: upload.clip,
            target: upload.target.clone(),
            place: self.target.place(),
            name: upload.name.to_owned(),
            object: session.object.clone(),
            is_once: self.target.is_once(&session.object),
            upload_id: session.upload_id.clone(),
            part_size: plan.part_size().as_bytes(),
            file: stamp,
            like: self.like.map(CloudCopy::video),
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
            // The copy it has to be like is known by its `ETag` alone, which takes MD5s.
            None if self.like.is_some_and(|copy| copy.crc64nvme.is_none()) => Proof::Ahead,
            None if plan.is_single() => Proof::Ahead,
            None => self.target.proof(),
        }
    }

    /// Makes the object and holds it against what was sent (module doc, One file, step 4).
    fn finish(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        run: &mut Run,
        backoff: &mut Backoff,
    ) -> Result<Uploaded, TransferError> {
        // A session the target began without checksums is proven by size and ETag alone.
        let crc64nvme = run.crc64nvme(self.target.proof());
        let sent_too = crc64nvme.filter(|_| run.session.checksum);
        let is_once = self.target.is_once(&run.session.object);
        let finished = self.attempt_on_lane(backoff, text!("call.finish"), || {
            self.target.finish(&run.session, &run.parts, sent_too)
        });
        let remote = match finished {
            Ok(remote) => {
                if !is_once {
                    note_made(upload, &mut run.journal, &remote);
                }
                remote
            }
            // An earlier try finished it (module doc, Under a name of its own).
            Err(TransferError::Target(error)) if error.is(Problem::Missing) && is_once => {
                RemoteRef::named(run.session.object.clone())
            }
            // It may have, and the file there may be another one's.
            Err(TransferError::Target(error)) if error.is(Problem::Missing) => {
                return Err(TargetError::taken(text!("call.finish")).into());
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
            remote: RemoteRef { etag: Some(stat.etag), version: stat.version, ..remote },
            file: stamp,
            crc64nvme: stat.crc64nvme.filter(|_| crc64nvme.is_some()),
            verdict,
            parts_sent: parts.saturating_sub(run.kept),
            parts_kept: run.kept,
        })
    }

    /// Aborts an upload that is given up and removes its journal, so the next try starts fresh. Both are
    /// best effort: an upload that stays is aborted by the sweep.
    fn give_up(&self, upload: &FileUpload<'_>, run: &Run, backoff: &mut Backoff) {
        run.journal.say_left();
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

/// A round that reached the parts landed none, or had them all and could not finish (module doc, A stuck
/// upload): the journal counts it for the next resume.
fn note_stalled(upload: &FileUpload<'_>, run: &mut Run) {
    if run.session.upload_id.is_none() {
        return;
    }
    let journal = &mut run.journal;
    journal.stalled = journal.stalled.saturating_add(1);
    tracing::warn!(
        "The upload of clip {} got no further this round ({} in a row, upload {}).",
        upload.clip,
        journal.stalled,
        journal.upload_id.as_deref().unwrap_or("-")
    );
    if let Err(error) = journal.save(upload.journal) {
        tracing::warn!("The journal of clip {} could not be written: {error}", upload.clip);
    }
}

/// Notes which file `remote` is, which a share just made of the upload of `journal` (`crate::journal`,
/// Whose the object is).
fn note_made(upload: &FileUpload<'_>, journal: &mut Journal, remote: &RemoteRef) {
    journal.made(remote);
    if let Err(error) = journal.save(upload.journal) {
        // Only a next try would miss it.
        tracing::warn!("The journal of clip {} was not written: {error}", upload.clip);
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
        TransferError::FileChanged | TransferError::WrongCopy(_) | TransferError::OtherVideo(_) => {
            true
        }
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
