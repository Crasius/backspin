//! Which clips retention removes (rule `desktop`, Clip library): pure, so it is planned and
//! tested without a disk; the caller deletes the plan for good with
//! [`crate::library::delete_clips`].
//!
//! Rules:
//! - Only auto clips and long recordings are ever candidates. Manual clips, exports and
//!   favourites never are, nor an auto clip the user kept ([`Label::Kept`]: trimmed or exported),
//!   nor a clip the user brought back to this PC from a copy (`Sidecar::brought_back`):
//!   the user wanted that clip here, so neither its age nor a budget takes it or its video.
//! - Age: with `max_age_days` set, every candidate older than that goes.
//! - Budget: candidates of a kind go oldest first until the rest of that kind's candidates fits
//!   `auto_clip_budget` or `recording_budget`. Protected clips do not count against a budget:
//!   it limits what retention manages, so many favourites never push out every other clip.
//! - Copies: a candidate with a copy that stands for its video as it is now loses only
//!   its video ([`Removes::VideoOnly`]) and stays in the library as a clip only on that copy; its
//!   video counts against the budget while it is here. That holds only while the copy's add-on
//!   is usable ([`UsableAddons`]: installed and switched on): while it is
//!   missing or off the candidate is held, video and all, and the budget may run over until the
//!   add-on is back. The plan takes the clips whose video is on this PC
//!   (`LibraryScan::entries`), so a clip only on a copy is never a candidate, and nothing here
//!   deletes a copy.

use bsp_model::clip::{ClipKind, Label};
use bsp_model::ids::ClipId;
use bsp_model::settings::StorageSettings;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use crate::addons::UsableAddons;
use crate::library::{ClipEntry, Removes};

const DAY_MS: i64 = 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    TooOld,
    OverBudget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Removal {
    pub id: ClipId,
    pub reason: Reason,
    /// The whole clip, or only its video when a copy stands for it (module doc).
    pub removes: Removes,
    pub size: ByteSize,
    pub created: WallTime,
}

/// What retention would remove now, oldest first, and how much that frees.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RetentionPlan {
    pub remove: Vec<Removal>,
    pub freed: ByteSize,
}

/// Plans the removals for `entries` at `now`, with the add-ons that are `usable` (module doc).
pub fn plan(
    entries: &[ClipEntry],
    storage: &StorageSettings,
    usable: &UsableAddons,
    now: WallTime,
) -> RetentionPlan {
    let oldest_kept = storage.max_age_days.map(|days| {
        WallTime::from_unix_millis(
            now.as_unix_millis().saturating_sub(i64::from(days).saturating_mul(DAY_MS)),
        )
    });
    let mut remove = Vec::new();
    for (kind, budget) in [
        (ClipKind::Auto, storage.auto_clip_budget),
        (ClipKind::Recording, storage.recording_budget),
    ] {
        let mut candidates: Vec<&ClipEntry> =
            entries.iter().filter(|e| e.sidecar.kind == kind && !is_protected(e)).collect();
        candidates.sort_by_key(|e| (e.sidecar.created, e.id));
        let mut used = candidates.iter().fold(ByteSize::ZERO, |sum, e| sum.saturating_add(e.size));
        for entry in candidates {
            let too_old = oldest_kept.is_some_and(|limit| entry.sidecar.created < limit);
            let reason = if too_old {
                Reason::TooOld
            } else if used > budget {
                Reason::OverBudget
            } else {
                continue;
            };
            if is_held(entry, usable) {
                continue;
            }
            used = used.saturating_sub(entry.size);
            let created = entry.sidecar.created;
            let removes = Removes::by_retention(entry);
            remove.push(Removal { id: entry.id, reason, removes, size: entry.size, created });
        }
    }
    remove.sort_by_key(|r| (r.created, r.id));
    let freed = remove.iter().fold(ByteSize::ZERO, |sum, r| sum.saturating_add(r.size));
    RetentionPlan { remove, freed }
}

fn is_protected(entry: &ClipEntry) -> bool {
    let sidecar = &entry.sidecar;
    sidecar.favourite || sidecar.brought_back || sidecar.labels.contains(&Label::Kept)
}

/// Whether a copy stands for the entry's video but its add-on is not usable (module doc).
fn is_held(entry: &ClipEntry, usable: &UsableAddons) -> bool {
    entry.standing_copy_of_video().is_some_and(|copy| !usable.contains(copy.addon.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::scan;
    use crate::scratch::{Scratch, copy_of, entry, sidecar, write_clip};

    const NOW: i64 = 100 * DAY_MS;

    fn clip(id: u128, kind: ClipKind, age_days: i64, mib: u64) -> ClipEntry {
        entry(sidecar(id, "cs2", kind, NOW - age_days * DAY_MS), ByteSize::from_mib(mib))
    }

    fn storage(auto_mib: u64, recording_mib: u64, max_age_days: Option<u32>) -> StorageSettings {
        StorageSettings {
            clips_folder: None,
            auto_clip_budget: ByteSize::from_mib(auto_mib),
            recording_budget: ByteSize::from_mib(recording_mib),
            max_age_days,
        }
    }

    fn removed(plan: &RetentionPlan) -> Vec<(u128, Reason)> {
        plan.remove.iter().map(|r| (r.id.as_u128(), r.reason)).collect()
    }

    #[test]
    fn the_oldest_candidates_go_until_each_kind_fits_its_budget() {
        let entries = [
            clip(1, ClipKind::Auto, 5, 40),
            clip(2, ClipKind::Auto, 3, 40),
            clip(3, ClipKind::Auto, 1, 40),
            clip(4, ClipKind::Recording, 9, 500),
            clip(5, ClipKind::Recording, 2, 500),
        ];
        let plan = plan_for(&entries, &storage(80, 600, None));
        assert_eq!(removed(&plan), [(4, Reason::OverBudget), (1, Reason::OverBudget)]);
        assert_eq!(plan.freed, ByteSize::from_mib(540));
        let fits = plan_for(&entries, &storage(120, 1000, None));
        assert_eq!(fits, RetentionPlan::default());
    }

    #[test]
    fn manual_clips_exports_favourites_and_kept_clips_are_never_removed() {
        let mut favourite = clip(3, ClipKind::Auto, 50, 900);
        favourite.sidecar.favourite = true;
        let mut kept = clip(4, ClipKind::Auto, 50, 900);
        kept.sidecar.labels.push(Label::Kept);
        let entries = [
            clip(1, ClipKind::Manual, 50, 900),
            clip(2, ClipKind::Export, 50, 900),
            favourite,
            kept,
            clip(5, ClipKind::Auto, 1, 10),
        ];
        let plan = plan_for(&entries, &storage(0, 0, Some(7)));
        assert_eq!(removed(&plan), [(5, Reason::OverBudget)], "protected clips do not count");
    }

    #[test]
    fn clips_past_the_age_limit_go_even_within_budget() {
        let entries = [
            clip(1, ClipKind::Auto, 31, 1),
            clip(2, ClipKind::Recording, 40, 1),
            clip(3, ClipKind::Auto, 29, 1),
        ];
        let plan = plan_for(&entries, &storage(1000, 1000, Some(30)));
        assert_eq!(removed(&plan), [(2, Reason::TooOld), (1, Reason::TooOld)]);
    }

    /// Bring back moves a clip, so an old auto clip comes back without a copy. Retention must not
    /// delete it, nor take its video where the copy stayed, by its age or for a budget; once the
    /// mark is cleared the clip is a candidate again.
    #[test]
    fn a_clip_the_owner_brought_back_is_never_removed() {
        let mut moved = clip(1, ClipKind::Auto, 50, 900);
        moved.sidecar.brought_back = true;
        let mut with_copy = clip(2, ClipKind::Recording, 50, 900);
        with_copy.sidecar.brought_back = true;
        with_copy.sidecar.copies.push(copy_of(&with_copy, true));
        let mut entries = [moved, with_copy, clip(3, ClipKind::Auto, 50, 10)];
        let strict = storage(0, 0, Some(7));
        assert_eq!(removed(&plan_for(&entries, &strict)), [(3, Reason::TooOld)]);
        entries[0].sidecar.brought_back = false;
        let plan = plan_for(&entries, &strict);
        assert_eq!(removed(&plan), [(1, Reason::TooOld), (3, Reason::TooOld)], "cleared");
    }

    fn removes(plan: &RetentionPlan) -> Vec<(u128, Removes)> {
        plan.remove.iter().map(|r| (r.id.as_u128(), r.removes)).collect()
    }

    /// A clip with a standing copy of its video loses only the video; one whose copy
    /// does not stand or is of an older video goes whole, as before.
    #[test]
    fn a_clip_with_a_standing_copy_of_its_video_loses_only_the_video() {
        let backed = clip(1, ClipKind::Auto, 40, 10);
        let mut standing = backed.clone();
        standing.sidecar.copies.push(copy_of(&backed, true));
        let mut unproven = clip(2, ClipKind::Auto, 40, 10);
        unproven.sidecar.copies.push(copy_of(&unproven, false));
        let mut stale = clip(3, ClipKind::Auto, 40, 10);
        stale.sidecar.copies.push(copy_of(&stale, true));
        stale.size = ByteSize::from_mib(4);
        let entries = [standing, unproven, stale, clip(4, ClipKind::Recording, 40, 10)];
        let plan = plan_for(&entries, &storage(1000, 1000, Some(30)));
        assert_eq!(
            removes(&plan),
            [
                (1, Removes::VideoOnly),
                (2, Removes::WholeClip),
                (3, Removes::WholeClip),
                (4, Removes::WholeClip),
            ]
        );
    }

    /// While the add-on of a standing copy is missing or off, retention holds the clip, video and
    /// all, and the budget runs over; a clip without such a copy goes as before.
    #[test]
    fn a_clip_whose_copys_add_on_is_missing_or_off_is_held() {
        let mut standing = clip(1, ClipKind::Auto, 40, 10);
        standing.sidecar.copies.push(copy_of(&standing, true));
        let entries = [standing, clip(2, ClipKind::Auto, 40, 10)];
        for usable in [UsableAddons::default(), UsableAddons::from_ids(["share"])] {
            let plan = plan(&entries, &storage(0, 0, Some(30)), &usable, at(NOW));
            assert_eq!(removes(&plan), [(2, Removes::WholeClip)], "{usable:?}");
            assert_eq!(plan.freed, ByteSize::from_mib(10));
        }
    }

    /// The plan over a scan: a clip only on a copy is no candidate, however old, and a manual
    /// clip with a copy stays protected.
    #[test]
    fn a_clip_only_on_a_copy_is_never_planned() {
        let scratch = Scratch::new("retention-remote-only");
        let paths = scratch.paths();
        let video = write_clip(&paths, "gone", &sidecar(1, "cs2", ClipKind::Auto, 0), b"video");
        write_clip(&paths, "here", &sidecar(2, "cs2", ClipKind::Auto, 1), b"video");
        let mut manual = sidecar(3, "cs2", ClipKind::Manual, 2);
        manual.copies.push(copy_of(&entry(manual.clone(), ByteSize::from_bytes(5)), true));
        write_clip(&paths, "manual", &manual, b"video");
        let gone = scan(&paths).entries.into_iter().find(|e| e.id.as_u128() == 1).unwrap();
        crate::library::update_sidecar(&gone, |s| s.copies.push(copy_of(&gone, true))).unwrap();
        std::fs::remove_file(video).unwrap();
        let library = scan(&paths);
        assert_eq!(library.remote_only.iter().map(|e| e.id.as_u128()).collect::<Vec<_>>(), [1]);
        let plan = plan_for(&library.entries, &storage(0, 0, Some(1)));
        assert_eq!(removed(&plan), [(2, Reason::TooOld)]);
    }

    fn at(millis: i64) -> WallTime {
        WallTime::from_unix_millis(millis)
    }

    /// The plan with the add-on of the tests' copies usable.
    fn plan_for(entries: &[ClipEntry], storage: &StorageSettings) -> RetentionPlan {
        plan(entries, storage, &UsableAddons::from_ids([bsp_model::addon::CLOUD_S3]), at(NOW))
    }
}
