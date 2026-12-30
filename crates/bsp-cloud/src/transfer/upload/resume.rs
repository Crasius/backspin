//! What an upload does with the journal of an earlier one (`super`, One file, step 1; A stuck
//! upload): it goes on with it, finds its object made, or takes back what it left and starts over.

use bsp_i18n::text;
use bsp_model::units::ByteSize;

use super::super::{Backoff, PartPlan, TransferError};
use super::{FileUpload, Run, Uploaded, Uploading, object_plan};
use crate::journal::{Journal, MAX_STALLED};
use crate::target::{Problem, Proof, Recorded, RemoteRef, RemoteStat, Resume, Session, there};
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
    /// The journal's upload, when it may go on; `None` when the upload starts over. What one that may
    /// not go on left at the target goes first.
    pub(super) fn resume(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        journal: Journal,
        backoff: &mut Backoff,
    ) -> Result<Option<Start>, TransferError> {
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
            self.abandon((upload, &journal), backoff)?;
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
            let run = Run {
                plan,
                session,
                journal,
                parts,
                kept: 0,
                proof,
                is_resumed: true,
                before: None,
            };
            return Ok(Some(Start::Run(Box::new(run))));
        };
        if let Some(why) = stuck(&journal) {
            tracing::info!(
                "The upload of clip {} starts over with a new upload: {why} (upload {upload_id}).",
                upload.clip
            );
            self.abandon((upload, &journal), backoff)?;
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
        let run =
            Run { plan, session, journal, parts, kept, proof, is_resumed: true, before: None };
        Ok(Some(Start::Run(Box::new(run))))
    }

    /// A journal with every part whose upload the target no longer knows, or one piece that went: the
    /// object was made and the journal outlived it (`super`). It is held against the journal's parts;
    /// anything but a copy of them starts the upload over.
    fn finished_before(
        &self,
        upload: &FileUpload<'_>,
        stamp: FileStamp,
        plan: PartPlan,
        journal: Journal,
        backoff: &mut Backoff,
    ) -> Result<Option<Start>, TransferError> {
        let Some(sent) = whole(&journal) else { return Ok(None) };
        let remote = RemoteRef::named(journal.object.clone());
        let look = || there(self.target, &remote.object);
        let Some(stat) = self.attempt_on_lane(backoff, text!("call.ask"), look)? else {
            return Ok(None);
        };
        if judge(&sent, &stat) != Verdict::Verified {
            return Ok(None);
        }
        let before = Recorded { object: journal.object.clone(), stat: stat.clone() };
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
        let (kept, before) = (plan.count(), Some(before));
        let run = Run { plan, session, journal, parts, kept, proof, is_resumed: true, before };
        Ok(Some(Start::Finished(Box::new(run), uploaded)))
    }

    /// Takes back what the upload of a journal that is not gone on with left at the target: the
    /// unfinished upload, or the object it became and what went beside it, as far as it is known for
    /// its own. The caller recorded none of it, or the journal would be gone.
    fn abandon(
        &self,
        (upload, journal): (&FileUpload<'_>, &Journal),
        backoff: &mut Backoff,
    ) -> Result<(), TransferError> {
        self.abort(&session_of(journal), backoff)?;
        // At another target the name says nothing.
        let sent = whole(journal).filter(|_| journal.target == *upload.target);
        let Some(sent) = sent else { return Ok(()) };
        let look = || there(self.target, &journal.object);
        let found = self.attempt_on_lane(backoff, text!("call.ask"), look)?;
        let Some(stat) = found.filter(|stat| judge(&sent, stat) == Verdict::Verified) else {
            return Ok(());
        };
        self.take_back(&Recorded { object: journal.object.clone(), stat });
        let by_id = journal
            .beside
            .values()
            .map(|object| Recorded { object: object.clone(), stat: RemoteStat::default() });
        for own in by_id.chain(journal.objects.values().cloned()) {
            self.take_back(&own);
        }
        Ok(())
    }
}

/// Why the upload of `journal` does not go on although it could (`super`, A stuck upload).
fn stuck(journal: &Journal) -> Option<String> {
    if journal.parts.is_empty() {
        return Some("none of its parts landed".to_owned());
    }
    let is_stuck = journal.stalled >= MAX_STALLED;
    is_stuck.then(|| format!("{} rounds in a row landed no part", journal.stalled))
}

/// What the parts of `journal` make, when all of them went.
fn whole(journal: &Journal) -> Option<Sent> {
    let is_single = journal.upload_id.is_none();
    if journal.parts.is_empty() || journal.bytes_done() != journal.file_size {
        return None;
    }
    let md5s: Vec<_> = journal.parts.iter().map(|part| part.md5).collect();
    let crc64nvme = crc64_of_parts(journal.parts.iter().map(|part| (part.crc64nvme, part.len)));
    let is_wanted = journal.checksum || journal.proof == Proof::Checksum || md5s.contains(&None);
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
