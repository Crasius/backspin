//! Aborting the unfinished uploads no journal names (`docs/architecture.md`, Cloud, The
//! upload, Leftovers).
//!
//! An unfinished multipart upload costs storage until it is aborted \[docs\]. A
//! crash between an upload's begin and its first journal write, a journal that was lost, and
//! an upload that was given up while the target did not answer all leave one behind. The
//! uploader runs [`sweep_leftovers`] at its start and once a day, alone, while no upload of
//! its own is on its way: it deletes the journals no upload resumes from any more (older than
//! `crate::journal::MAX_AGE`, so a clip that was deleted or never came back holds nothing at
//! the target for longer), then aborts every unfinished upload under the root that no
//! remaining journal names ([`abort_leftovers`]). An upload a young journal names is kept:
//! the clip's next try resumes it.
//!
//! Not every target lists the uploads under a folder: `MinIO` answers that listing with nothing
//! and lists by an object's whole name only \[seen in the end-to-end check\]. So an upload
//! that starts fresh first aborts what is unfinished of its own object
//! (`crate::transfer::upload`), which every target can list.
//!
//! The target lists every unfinished upload under its root, whoever began it: a second PC that
//! uploads to the same prefix of the same bucket would lose its running uploads to this sweep.
//! One prefix per PC is the settings' business; this module cannot tell.

use std::collections::BTreeSet;
use std::path::Path;

use bsp_model::time::WallTime;

use crate::journal;
use crate::target::{Problem, Target, TargetError};

/// The sweep of the journals in `journals` and of the unfinished uploads under the root of
/// `target` at `now` (module doc); how many uploads it aborted.
pub fn sweep_leftovers(
    target: &dyn Target,
    journals: &Path,
    now: WallTime,
) -> Result<u32, TargetError> {
    let expired = journal::remove_expired(journals, now);
    if expired > 0 {
        tracing::info!("Removed {expired} upload journals too old to resume.");
    }
    abort_leftovers(target, None, &journal::upload_ids(journals))
}

/// Aborts every unfinished upload of `object`, or with `None` under the root of `target`,
/// whose id is not in `keep`; how many it aborted.
pub fn abort_leftovers(
    target: &dyn Target,
    object: Option<&str>,
    keep: &BTreeSet<String>,
) -> Result<u32, TargetError> {
    let mut aborted = 0_u32;
    for session in target.unfinished(object)? {
        let kept = session.upload_id.as_ref().is_none_or(|id| keep.contains(id));
        if kept {
            continue;
        }
        match target.abort(&session) {
            Ok(()) => aborted += 1,
            // Finished or aborted since the listing.
            Err(error) if error.is(Problem::Missing) => {}
            Err(error) => return Err(error),
        }
    }
    if aborted > 0 {
        tracing::info!("Aborted {aborted} unfinished uploads that no journal names.");
    }
    Ok(aborted)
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

    #[test]
    fn only_the_uploads_no_journal_names_are_aborted() {
        let target = FakeTarget::new();
        let begin = |name: &str| {
            let plan = ObjectPlan {
                name: name.to_owned(),
                is_full_name: false,
                size: ByteSize::from_bytes(100),
                part_size: ByteSize::from_bytes(10),
                checksum: false,
                clip: None,
            };
            target.begin(&plan, None).unwrap().upload_id.unwrap()
        };
        let (ours, lost, crashed) = (begin("a.mp4"), begin("b.mp4"), begin("c.mp4"));
        let keep = BTreeSet::from([ours.clone()]);
        assert_eq!(abort_leftovers(&target, Some("z.mp4"), &keep), Ok(0), "none of that object");
        assert_eq!(abort_leftovers(&target, Some("b.mp4"), &keep), Ok(1), "the one of that object");
        assert_eq!(abort_leftovers(&target, None, &keep), Ok(1));
        let left: Vec<_> =
            target.unfinished(None).unwrap().into_iter().map(|s| s.upload_id).collect();
        assert_eq!(left, [Some(ours)], "{lost} and {crashed} are gone");
        assert_eq!(abort_leftovers(&target, None, &keep), Ok(0), "nothing left to abort");
    }

    /// What an earlier run left (a kill, a crash, a power loss, a clip that never came back):
    /// the sweep at the next start aborts the upload no journal names and the one whose journal
    /// is too old to resume, deletes that journal, and keeps the upload a young journal names.
    #[test]
    fn the_sweep_aborts_what_an_earlier_run_left_and_keeps_what_a_young_journal_resumes() {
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
                clip: None,
            };
            target.begin(&plan, None).unwrap()
        };
        let now = WallTime::from_unix_millis(1_794_500_000_000);
        let journal = |clip: u128, session: &crate::target::Session, started: WallTime| {
            let path = dir.join(format!("{clip}.json"));
            Journal::open(Opening {
                clip: ClipId::from_u128(clip),
                target: TargetId::new("fake").unwrap(),
                name: session.object.clone(),
                object: session.object.clone(),
                upload_id: session.upload_id.clone(),
                part_size: 10,
                file: FileStamp { size: ByteSize::from_bytes(100), modified: started },
                started,
                checksum: false,
                proof: Proof::Ahead,
            })
            .save(&path)
            .unwrap();
            path
        };
        let (young, old, lost) = (begin("young.mp4"), begin("old.mp4"), begin("lost.mp4"));
        let young_journal = journal(1, &young, now);
        let a_week_ago = WallTime::from_unix_millis(now.as_unix_millis() - MAX_AGE.as_millis() - 1);
        let old_journal = journal(2, &old, a_week_ago);

        assert_eq!(sweep_leftovers(&target, &dir, now), Ok(2), "{lost:?} and {old:?} are aborted");
        let left: Vec<_> =
            target.unfinished(None).unwrap().into_iter().map(|s| s.upload_id).collect();
        assert_eq!(left, [young.upload_id], "the young journal's upload stays for its resume");
        assert!(young_journal.exists() && !old_journal.exists(), "the old journal is gone");
        assert_eq!(sweep_leftovers(&target, &dir, now), Ok(0), "nothing left to abort");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
