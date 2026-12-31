//! Aborting the unfinished uploads nobody goes on with (`docs/architecture.md`, Cloud, The
//! upload, Leftovers).
//!
//! An unfinished multipart upload costs storage until it is aborted \[docs\]. A
//! crash between an upload's begin and its first journal write, a journal that was lost, and
//! an upload that was given up while the target did not answer all leave one behind. The
//! uploader runs [`sweep_leftovers`] at its start and once a day, alone, while no upload of
//! its own is on its way.
//!
//! # Whose they are
//! The target lists every unfinished upload under its root, whoever began it, and a second PC of the
//! user may upload to the same place at this moment. So one goes only when nobody can go on with it:
//! - this PC began it and its journal is too old to resume (`crate::journal::MAX_AGE`; the journal
//!   goes with it, so a clip that was deleted or never came back holds nothing at the target for
//!   longer). One that went to another folder on a share is not looked for in this one;
//! - or it began longer ago than any PC resumes one (`OVER`), whatever became of its journal;
//! - or it is a speed test's (`crate::measure`), which nobody resumes.
//!
//! Every other one stays: the clip's next try goes on with it, here or there. So does one that the target
//! refuses to end: it holds up nothing else, and the next sweep asks again.
//!
//! Not every target lists the uploads under a folder: `MinIO` answers that listing with nothing
//! and lists by an object's whole name only \[seen in the end-to-end check\]. Its server drops an upload
//! nobody goes on with by itself, after a day unless it is set otherwise (`stale_uploads_expiry`
//! \[docs: <https://docs.min.io/enterprise/aistor-object-store/reference/aistor-server/settings/core/>\]).

use std::path::Path;

use bsp_model::time::{HNS_PER_SEC, TimeSpan, WallTime};

use crate::journal::{self, MAX_AGE};
use crate::measure::OBJECT;
use crate::target::{ErrorClass, Problem, Session, Target, TargetError, Unfinished};

/// Nobody goes on with an upload that began this long ago: a day more than a journal is resumed, for
/// clocks that differ.
const OVER: TimeSpan = TimeSpan::from_hns(MAX_AGE.as_hns() + 24 * 3600 * HNS_PER_SEC);

/// The sweep of the journals in `journals` and of the unfinished uploads under the root of
/// `target` at `now` (module doc); how many uploads it aborted.
pub fn sweep_leftovers(
    target: &dyn Target,
    journals: &Path,
    now: WallTime,
) -> Result<u32, TargetError> {
    let expired = journal::remove_expired(journals, target.place().as_deref(), now);
    if !expired.is_empty() {
        tracing::info!("Removed {} upload journals too old to resume.", expired.len());
    }
    let keep = journal::upload_ids(journals);
    let goes = |upload: &Unfinished| {
        let is_kept = upload.session.upload_id.as_ref().is_none_or(|id| keep.contains(id));
        !is_kept && (is_over(upload, now) || upload.session.object.ends_with(OBJECT))
    };
    let mut aborted = 0;
    let mut give_up = |session: &Session| match abort(target, session) {
        Err(error) if error.class() != ErrorClass::Later => {
            tracing::warn!("An unfinished upload stays at the target: {error}");
            Ok(())
        }
        ended => ended.map(|count| aborted += count),
    };
    expired.iter().try_for_each(&mut give_up)?;
    for upload in target.unfinished(None)?.iter().filter(|upload| goes(upload)) {
        give_up(&upload.session)?;
    }
    if aborted > 0 {
        tracing::info!("Aborted {aborted} unfinished uploads nobody goes on with.");
    }
    Ok(aborted)
}

/// Whether nobody goes on with `upload` at `now`, by its age (module doc, Whose they are).
fn is_over(upload: &Unfinished, now: WallTime) -> bool {
    upload.since.is_some_and(|since| {
        now.as_unix_millis().saturating_sub(since.as_unix_millis()) > OVER.as_millis()
    })
}

/// Aborts the unfinished uploads of `object` that `goes` names; how many it aborted.
pub fn abort_leftovers(
    target: &dyn Target,
    object: &str,
    goes: &dyn Fn(&Unfinished) -> bool,
) -> Result<u32, TargetError> {
    let mut aborted = 0;
    for upload in target.unfinished(Some(object))?.iter().filter(|upload| goes(upload)) {
        aborted += abort(target, &upload.session)?;
    }
    Ok(aborted)
}

/// Aborts one; none when it was finished or aborted since the listing.
fn abort(target: &dyn Target, session: &Session) -> Result<u32, TargetError> {
    match target.abort(session) {
        Ok(()) => Ok(1),
        Err(error) if error.is(Problem::Missing) => Ok(0),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::ids::ClipId;
    use bsp_model::units::ByteSize;

    use super::*;
    use crate::TargetId;
    use crate::journal::{Journal, MAX_AGE, Opening};
    use crate::target::fake::FakeTarget;
    use crate::target::{ObjectPlan, Proof};
    use crate::verify::FileStamp;

    /// What an earlier run left (a kill, a crash, a power loss, a clip that never came back) goes
    /// once nobody can go on with it. Regression: the sweep of one PC aborted what another one was
    /// uploading to the same place.
    #[test]
    fn the_sweep_aborts_what_nobody_resumes_and_leaves_another_pcs_uploads_alone() {
        let target = FakeTarget::new();
        let dir = std::env::temp_dir()
            .join("bsp-cloud-tests")
            .join(format!("sweep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let begin = |name: &str| {
            let plan = ObjectPlan {
                name: name.to_owned(),
                is_full_name: false,
                size: ByteSize::from_bytes(100),
                part_size: ByteSize::from_bytes(10),
                checksum: false,
                over: None,
            };
            target.begin(&plan, None).unwrap()
        };
        let now = WallTime::from_unix_millis(1_794_500_000_000);
        let ago = |span: TimeSpan| {
            WallTime::from_unix_millis(now.as_unix_millis() - span.as_millis() - 1)
        };
        target.at(now);
        let journal = |clip: u128, session: &crate::target::Session, started: WallTime| {
            let path = dir.join(format!("{clip}.json"));
            Journal::open(Opening {
                clip: ClipId::from_u128(clip),
                target: TargetId::new("fake").unwrap(),
                place: None,
                name: session.object.clone(),
                object: session.object.clone(),
                is_once: false,
                upload_id: session.upload_id.clone(),
                part_size: 10,
                file: FileStamp { size: ByteSize::from_bytes(100), modified: started },
                like: None,
                started,
                checksum: false,
                proof: Proof::Ahead,
            })
            .save(&path)
            .unwrap();
            path
        };
        let (young, others) = (begin("young.mp4"), begin("others.mp4"));
        let _speed_test = begin(OBJECT);
        target.at(ago(MAX_AGE));
        let (old, others_old) = (begin("old.mp4"), begin("others-old.mp4"));
        target.at(ago(OVER));
        let lost = begin("lost.mp4");
        let young_journal = journal(1, &young, now);
        let old_journal = journal(2, &old, ago(MAX_AGE));

        assert_eq!(sweep_leftovers(&target, &dir, now), Ok(3), "{old:?}, {lost:?}, the speed test");
        let left: Vec<_> = target.unfinished(None).unwrap();
        let left: Vec<_> = left.into_iter().map(|upload| upload.session).collect();
        for kept in [young, others, others_old] {
            assert!(left.contains(&Session { checksum: false, ..kept.clone() }), "{kept:?}");
        }
        assert_eq!(left.len(), 3);
        assert!(young_journal.exists() && !old_journal.exists(), "the old journal is gone");
        assert_eq!(sweep_leftovers(&target, &dir, now), Ok(0), "nothing left to abort");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
