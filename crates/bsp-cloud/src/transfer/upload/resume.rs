//! What an upload does with the journal of an earlier one (`super`, One file, step 1; A stuck
//! upload): it goes on with it, finds its object made, or ends the unfinished upload and starts over.
//! One that went to another place is none: nothing there is asked or touched. One of an earlier build that
//! may not go on starts over whatever the target says to its end: a key may upload and still not end one.
//! An object that is whole stays (`crate::journal`, What it leaves).

use bsp_i18n::text;
use bsp_model::units::ByteSize;

use super::super::{Backoff, PartPlan, TransferError};
use super::{FileUpload, Run, Uploaded, Uploading, object_plan};
use crate::CloudCopy;
use crate::journal::{Journal, MAX_STALLED};
use crate::target::{ErrorClass, Problem, Proof, RemoteRef, Resume, Session, there};
use crate::verify::{FileStamp, Sent, Verdict, crc64_of_parts, etag_of_parts, judge};

/// What the look at the journal led to.
pub(super) enum Start {
    Run(Box<Run>),
    /// The journal's upload was finished before; the object is there. The run has every part.
    Finished(Box<Run>, Uploaded),
}

/// The look at an earlier journal, for an upload (module doc).
pub(super) struct Resuming<'r, 't, 'a>(pub(super) &'r Uploading<'t, 'a>);

impl<'t, 'a> std::ops::Deref for Resuming<'_, 't, 'a> {
    type Target = Uploading<'t, 'a>;

    fn deref(&self) -> &Uploading<'t, 'a> {
        self.0
    }
}

impl Resuming<'_, '_, '_> {
    /// The journal's upload, when it may go on; `None` when the upload starts over. One that may not go
    /// on is aborted first.
    pub(super) fn resume(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        journal: Journal,
        backoff: &mut Backoff,
    ) -> Result<Option<Start>, TransferError> {
        if journal.place != self.target.place() {
            tracing::info!(
                "The upload of clip {} starts over: it went to another folder.",
                upload.clip
            );
            journal.say_left();
            return Ok(None);
        }
        let Some(plan) = self.plan_of(upload, stamp, &journal) else {
            self.end(upload, &session_of(&journal), "its file or its journal changed", backoff)?;
            journal.say_left();
            return Ok(None);
        };
        let object = object_plan(upload, journal.object.clone(), &plan);
        let Some(upload_id) = journal.upload_id.clone() else {
            if !journal.parts.is_empty() {
                return self.finished_before(upload, stamp, plan, journal, backoff);
            }
            // Its answer may have been lost: the send looks first.
            let begin = || self.target.begin(&object, None);
            let session = self.attempt_on_lane(backoff, text!("call.begin"), begin)?;
            let (parts, proof) = (Vec::new(), journal.proof);
            let run = Run { plan, session, journal, parts, kept: 0, proof, is_resumed: true };
            return Ok(Some(Start::Run(Box::new(run))));
        };
        if let Some(why) = stuck(&journal) {
            self.end(upload, &session_of(&journal), &why, backoff)?;
            return Ok(None);
        }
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
            self.end(upload, &session, "the target holds other parts than its journal", backoff)?;
            return Ok(None);
        }
        let kept = u32::try_from(journal.parts.len()).unwrap_or(u32::MAX);
        let proof = journal.proof;
        let is_summed = session.checksum || proof == Proof::Checksum;
        if is_summed && journal.parts.iter().any(|part| part.crc64nvme.is_none()) {
            self.end(upload, &session, "its journal lacks a part's checksum", backoff)?;
            return Ok(None);
        }
        tracing::info!(
            "The upload of clip {} goes on with {kept} of {} parts done.",
            upload.clip,
            plan.count()
        );
        let parts = journal.parts.clone();
        let run = Run { plan, session, journal, parts, kept, proof, is_resumed: true };
        Ok(Some(Start::Run(Box::new(run))))
    }

    /// The parts of the journal's upload, when it is still the one of `upload`.
    fn plan_of(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        journal: &Journal,
    ) -> Option<PartPlan> {
        let now = self.pace.clock.wall_now();
        PartPlan::with_part_size(stamp.size, journal.part_size)
            .filter(|_| journal.describes(upload.target, upload.name, stamp, now))
            .filter(|_| journal.checksum == upload.checksum)
            .filter(|_| journal.like == self.like.map(CloudCopy::video))
            // Its parts carry the sums of that proof.
            .filter(|plan| journal.proof == self.proof_of(plan))
            // An earlier build began it under a name that others may have by now.
            .filter(|_| self.target.may_go_on(&journal.object))
    }

    /// Ends `session`, the unfinished upload of an earlier try that does not go on because of `why`. One of
    /// an earlier build stays unfinished where the target refuses to end it (module doc); an error that
    /// passes is one for the new upload too.
    fn end(
        &self,
        upload: &FileUpload<'_>,
        session: &Session,
        why: &str,
        backoff: &mut Backoff,
    ) -> Result<(), TransferError> {
        tracing::info!("The upload of clip {} starts over: {why}.", upload.clip);
        match self.abort(session, backoff) {
            Err(TransferError::Target(error))
                if !self.target.may_go_on(&session.object)
                    && error.class() != ErrorClass::Later =>
            {
                tracing::warn!("An upload of an earlier build stays unfinished: {error}");
                Ok(())
            }
            ended => ended,
        }
    }

    /// A journal with every part whose upload the target no longer knows, or one piece that went: the
    /// object may have been made and the journal outlived it (`super`). It has to be this upload's
    /// (`crate::journal`, Whose the object is) and hold the journal's parts. Anything else starts the upload
    /// over.
    fn finished_before(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        plan: PartPlan,
        journal: Journal,
        backoff: &mut Backoff,
    ) -> Result<Option<Start>, TransferError> {
        let Some(sent) = whole(&journal, self.target.proof()) else { return Ok(None) };
        let remote = RemoteRef::named(journal.object.clone());
        let look = || there(self.target, &remote.object);
        let Some(stat) = self.attempt_on_lane(backoff, text!("call.ask"), look)? else {
            return Ok(None);
        };
        let is_ours = self.target.is_once(&journal.object) || journal.is_made(&stat);
        if !is_ours || judge(&sent, &stat) != Verdict::Verified {
            return Ok(None);
        }
        tracing::info!(
            "The upload of clip {} was finished before; its object is on the target.",
            upload.clip
        );
        let uploaded = Uploaded {
            remote: RemoteRef { etag: Some(stat.etag), version: stat.version, ..remote },
            file: stamp,
            crc64nvme: sent.crc64nvme,
            verdict: Verdict::Verified,
            parts_sent: 0,
            parts_kept: plan.count(),
        };
        let session = session_of(&journal);
        let (parts, proof) = (journal.parts.clone(), journal.proof);
        let kept = plan.count();
        let run = Run { plan, session, journal, parts, kept, proof, is_resumed: true };
        Ok(Some(Start::Finished(Box::new(run), uploaded)))
    }
}

/// Why the upload of `journal` does not go on although it could (`super`, A stuck upload).
fn stuck(journal: &Journal) -> Option<String> {
    if journal.parts.is_empty() {
        return Some("none of its parts landed".to_owned());
    }
    let is_stuck = journal.stalled >= MAX_STALLED;
    is_stuck.then(|| format!("it got no further {} rounds in a row", journal.stalled))
}

/// What the parts of `journal` make, when all of them went to a target that proves by `target`.
fn whole(journal: &Journal, target: Proof) -> Option<Sent> {
    let is_single = journal.upload_id.is_none();
    if journal.parts.is_empty() || journal.bytes_done() != journal.file_size {
        return None;
    }
    let md5s: Vec<_> = journal.parts.iter().map(|part| part.md5).collect();
    let crc64nvme = crc64_of_parts(journal.parts.iter().map(|part| (part.crc64nvme, part.len)));
    let is_kept = [journal.proof, target].contains(&Proof::Checksum);
    let is_wanted = journal.checksum || is_kept || md5s.contains(&None);
    Some(Sent {
        size: ByteSize::from_bytes(journal.file_size),
        etag: etag_of_parts(&md5s, is_single),
        crc64nvme: crc64nvme.filter(|_| is_wanted),
    })
}

/// The upload `journal` names, to give it up.
fn session_of(journal: &Journal) -> Session {
    Session {
        object: journal.object.clone(),
        upload_id: journal.upload_id.clone(),
        held: Vec::new(),
        checksum: journal.checksum,
        over: None,
    }
}
