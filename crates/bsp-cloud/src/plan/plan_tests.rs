use std::path::PathBuf;

use crate::settings::{AgeUnit, UploadAge, UploadKinds};
use crate::{CloudCopy, Objects};
use bsp_model::clip::{ClipKind, Sidecar};
use bsp_model::units::ByteSize;
use bsp_store::library::ClipFiles;

use super::*;

const DAY: i64 = 86_400_000;
const MINUTE: i64 = 60_000;
/// The wall time of every test: day 1000 after the epoch.
const NOW: WallTime = WallTime::from_unix_millis(1000 * DAY);

fn days_ago(days: i64) -> WallTime {
    WallTime::from_unix_millis(NOW.as_unix_millis() - days * DAY)
}

fn minutes_ago(minutes: i64) -> WallTime {
    WallTime::from_unix_millis(NOW.as_unix_millis() - minutes * MINUTE)
}

/// A clip created `age_days` ago whose video was last written then.
fn clip(id: u128, kind: ClipKind, age_days: i64) -> ClipEntry {
    let mut sidecar: Sidecar = serde_json::from_str(
        r#"{"version":3,"id":"1","game":"cs2","game_name":"CS2","kind":"auto","created":1,
        "duration":10,"video":{"codec":"av1","width":1,"height":1,
        "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
    )
    .unwrap();
    sidecar.id = ClipId::from_u128(id);
    sidecar.kind = kind;
    sidecar.created = days_ago(age_days);
    ClipEntry {
        id: sidecar.id,
        sidecar,
        video_path: PathBuf::from(format!("clips/cs2/{id}.mp4")),
        sidecar_path: PathBuf::from(format!("clips/cs2/{id}.json")),
        size: ByteSize::from_mib(100),
        modified: days_ago(age_days),
        files: ClipFiles::default(),
    }
}

fn target() -> TargetId {
    TargetId::new("r2").unwrap()
}

/// A copy of `entry`'s video as it is now.
fn copy_of(entry: &ClipEntry, on: &TargetId, verified: bool) -> CloudCopy {
    CloudCopy {
        beside: std::collections::BTreeMap::new(),
        sent: std::collections::BTreeMap::new(),
        objects: Objects::default(),
        target: on.clone(),
        object: format!("backspin/cs2/{}.mp4", entry.id),
        size: entry.size,
        file_modified: entry.modified,
        etag: "\"e\"".to_owned(),
        crc64nvme: None,
        uploaded: NOW,
        verified,
        left: Vec::new(),
    }
}

fn settings(count: u32, unit: AgeUnit) -> CloudSettings {
    CloudSettings { upload_after: UploadAge { count, unit }, ..CloudSettings::default() }
}

struct Case<'a> {
    entries: &'a [ClipEntry],
    settings: CloudSettings,
    asked: &'a [ClipId],
    complete: &'a [ClipId],
    skipped: &'a [FailedUpload],
}

impl<'a> Case<'a> {
    fn of(entries: &'a [ClipEntry]) -> Self {
        Self {
            entries,
            settings: settings(1, AgeUnit::Days),
            asked: &[],
            complete: &[],
            skipped: &[],
        }
    }

    fn plan(&self) -> Plan {
        plan(&PlanInput {
            entries: self.entries,
            settings: &self.settings,
            target: &target(),
            now: NOW,
            asked: self.asked,
            complete: self.complete,
            skipped: self.skipped,
        })
    }

    /// The ids of the due clips, in order.
    fn due(&self) -> Vec<u128> {
        self.plan().due.iter().map(|due| due.clip.as_u128()).collect()
    }
}

#[test]
fn a_clip_is_due_once_it_is_older_than_the_age_in_each_unit() {
    let entries =
        [1_i64, 2, 7, 8, 30, 31].map(|days| clip(days.unsigned_abs().into(), ClipKind::Auto, days));
    for (count, unit, due) in [
        (1, AgeUnit::Days, vec![31, 30, 8, 7, 2, 1]),
        (2, AgeUnit::Days, vec![31, 30, 8, 7, 2]),
        (1, AgeUnit::Weeks, vec![31, 30, 8, 7]),
        (4, AgeUnit::Weeks, vec![31, 30]),
        (1, AgeUnit::Months, vec![31, 30]),
        (2, AgeUnit::Months, vec![]),
    ] {
        let case = Case { settings: settings(count, unit), ..Case::of(&entries) };
        assert_eq!(case.due(), due, "{count} {unit:?}: the oldest first");
    }
}

#[test]
fn the_age_counts_from_created_to_the_millisecond_and_names_the_next_change() {
    let mut young = clip(1, ClipKind::Auto, 1);
    young.sidecar.created = WallTime::from_unix_millis(NOW.as_unix_millis() - DAY + 1);
    let entries = [young];
    let plan = Case::of(&entries).plan();
    assert!(plan.due.is_empty(), "one millisecond short of a day");
    assert_eq!(plan.next_change, Some(WallTime::from_unix_millis(NOW.as_unix_millis() + 1)));

    let mut old = entries;
    old[0].sidecar.created = days_ago(1);
    let plan = Case::of(&old).plan();
    assert_eq!(plan.due, [Due { clip: ClipId::from_u128(1), entry: 0, asked: false }]);
    assert_eq!(plan.next_change, None, "nothing waits for time");
}

#[test]
fn only_the_kinds_the_owner_chose_are_due() {
    let entries = [
        clip(1, ClipKind::Auto, 5),
        clip(2, ClipKind::Manual, 4),
        clip(3, ClipKind::Export, 3),
        clip(4, ClipKind::Recording, 2),
    ];
    let kinds = |auto_clips, manual_clips, recordings| {
        let kinds = UploadKinds { auto_clips, manual_clips, recordings };
        Case {
            settings: CloudSettings { kinds, ..settings(1, AgeUnit::Days) },
            ..Case::of(&entries)
        }
    };
    assert_eq!(Case::of(&entries).due(), [1, 2, 3], "the default: no long recordings");
    assert_eq!(kinds(true, false, false).due(), [1]);
    assert_eq!(kinds(false, true, false).due(), [2, 3], "an export goes with the manual clips");
    assert_eq!(kinds(false, false, true).due(), [4]);
    assert_eq!(kinds(false, false, false).due(), [0_u128; 0]);
    assert_eq!(kinds(false, false, false).plan().next_change, None);
}

#[test]
fn a_video_changed_in_the_last_ten_minutes_waits() {
    let mut growing = clip(1, ClipKind::Auto, 3);
    growing.modified = minutes_ago(9);
    let mut settled = clip(2, ClipKind::Auto, 2);
    settled.modified = minutes_ago(10);
    let mut wrong_clock = clip(3, ClipKind::Auto, 1);
    wrong_clock.modified = WallTime::from_unix_millis(NOW.as_unix_millis() + 10 * MINUTE);
    let mut just_ahead = clip(4, ClipKind::Auto, 1);
    just_ahead.modified = WallTime::from_unix_millis(NOW.as_unix_millis() + MINUTE);
    let entries = [growing, settled, wrong_clock, just_ahead];
    let plan = Case::of(&entries).plan();
    let due: Vec<u128> = plan.due.iter().map(|due| due.clip.as_u128()).collect();
    assert_eq!(due, [2, 3], "ten minutes are enough; a time far ahead is no recent write");
    assert_eq!(
        plan.next_change,
        Some(WallTime::from_unix_millis(NOW.as_unix_millis() + MINUTE)),
        "the one written nine minutes ago is next"
    );
}

#[test]
fn a_copy_of_the_video_as_it_is_ends_the_clips_turn_and_a_replaced_video_is_due_again() {
    let other = TargetId::new("b2").unwrap();
    let mut verified = clip(1, ClipKind::Auto, 9);
    verified.sidecar.copies = vec![copy_of(&verified, &target(), true).into_copy("R2")];
    let mut unverified = clip(2, ClipKind::Auto, 8);
    unverified.sidecar.copies = vec![copy_of(&unverified, &target(), false).into_copy("R2")];
    let mut elsewhere = clip(3, ClipKind::Auto, 7);
    elsewhere.sidecar.copies = vec![copy_of(&elsewhere, &other, true).into_copy("R2")];
    let mut trimmed = clip(4, ClipKind::Auto, 6);
    trimmed.sidecar.copies = vec![copy_of(&trimmed, &target(), true).into_copy("R2")];
    trimmed.size = ByteSize::from_mib(40);
    let mut rewritten = clip(5, ClipKind::Auto, 5);
    rewritten.sidecar.copies = vec![copy_of(&rewritten, &target(), true).into_copy("R2")];
    rewritten.modified = days_ago(1);
    let mut lost = clip(6, ClipKind::Auto, 4);
    lost.sidecar.copies = vec![copy_of(&lost, &target(), true).lost().into_copy("R2")];
    let entries = [verified, unverified, elsewhere, trimmed, rewritten, lost];
    assert_eq!(
        Case::of(&entries).due(),
        [3, 4, 5, 6],
        "a copy on another target or one the target lost is none here; another size or time is another \
         video"
    );
}

#[test]
fn a_clip_the_target_refused_is_skipped_until_its_retry_time() {
    let entries = [clip(1, ClipKind::Auto, 3), clip(2, ClipKind::Auto, 2)];
    let refused = |retry_after| {
        [FailedUpload { clip: ClipId::from_u128(1), reason: "refused".into(), retry_after }]
    };
    let later = WallTime::from_unix_millis(NOW.as_unix_millis() + 60 * MINUTE);
    let skipped = refused(later);
    let case = Case { skipped: &skipped, ..Case::of(&entries) };
    assert_eq!(case.due(), [2]);
    assert_eq!(case.plan().next_change, Some(later));

    let over = refused(NOW);
    assert_eq!(Case { skipped: &over, ..Case::of(&entries) }.due(), [1, 2], "the skip ended");
}

#[test]
fn upload_now_puts_a_clip_first_whatever_its_age_kind_or_refusal() {
    let mut fresh = clip(4, ClipKind::Recording, 0);
    fresh.modified = minutes_ago(30);
    let entries = [clip(1, ClipKind::Auto, 3), clip(2, ClipKind::Auto, 2), fresh];
    let id = ClipId::from_u128;
    let asked = [id(4), id(2), id(4), id(99)];
    let skipped =
        [FailedUpload { clip: id(4), reason: "refused".into(), retry_after: days_ago(-1) }];
    let plan = Case { asked: &asked, skipped: &skipped, ..Case::of(&entries) }.plan();
    assert_eq!(
        plan.due,
        [
            Due { clip: id(4), entry: 2, asked: true },
            Due { clip: id(2), entry: 1, asked: true },
            Due { clip: id(1), entry: 0, asked: false },
        ],
        "in the order asked, each once; an id the library does not hold is dropped"
    );
    assert_eq!((plan.held, plan.next_change), (vec![], None));
}

#[test]
fn upload_now_still_waits_for_a_settling_video_and_skips_a_proven_copy() {
    let mut saving = clip(1, ClipKind::Manual, 0);
    saving.modified = minutes_ago(4);
    let mut proven = clip(2, ClipKind::Manual, 5);
    proven.sidecar.copies = vec![copy_of(&proven, &target(), true).into_copy("R2")];
    let mut unproven = clip(3, ClipKind::Manual, 5);
    unproven.sidecar.copies = vec![copy_of(&unproven, &target(), false).into_copy("R2")];
    let entries = [saving, proven, unproven];
    let id = ClipId::from_u128;
    let asked = [id(1), id(2), id(3)];
    let plan = Case { asked: &asked, ..Case::of(&entries) }.plan();
    let settled = WallTime::from_unix_millis(NOW.as_unix_millis() + 6 * MINUTE);
    assert_eq!(plan.due, [Due { clip: id(3), entry: 2, asked: true }], "unproven: once more");
    assert_eq!(plan.held, [Held { clip: id(1), until: settled }]);
    assert_eq!(plan.next_change, Some(settled));
}

/// The app trimmed a clip that was only on its copy and asks for its upload. The cut
/// replaced the video a moment ago and the copy is of the old video; the clip goes at once,
/// since the write the wait is for has ended.
#[test]
fn a_video_the_app_finished_writing_does_not_wait_to_settle() {
    let mut trimmed = clip(1, ClipKind::Auto, 40);
    trimmed.sidecar.copies = vec![copy_of(&trimmed, &target(), true).into_copy("R2")];
    trimmed.modified = minutes_ago(0);
    trimmed.size = ByteSize::from_mib(3);
    let entries = [trimmed];
    let asked = [ClipId::from_u128(1)];
    let waits = Case { asked: &asked, ..Case::of(&entries) }.plan();
    assert_eq!((waits.due.len(), waits.held.len()), (0, 1), "an ask alone waits 10 minutes");
    let plan = Case { asked: &asked, complete: &asked, ..Case::of(&entries) }.plan();
    assert_eq!(plan.due, [Due { clip: asked[0], entry: 0, asked: true }]);
    assert_eq!(plan.held, vec![]);
}

/// A clip the user moved from this place to another one never goes back by its age, for every
/// storage add-on; another add-on's place still gets it, and so does the user's own upload.
#[test]
fn a_clip_moved_to_another_place_does_not_come_back_by_itself() {
    let mut moved = clip(1, ClipKind::Auto, 40);
    for addon in ["cloud-s3", "share", "backspin-cloud"] {
        moved.sidecar.moved_from = vec![bsp_model::addon::AddonId::new(addon).unwrap()];
        let entries = [moved.clone()];
        let settings = settings(1, AgeUnit::Days);
        let due = |asked: &[ClipId], of: &str| {
            let input = PlanInput {
                entries: &entries,
                settings: &settings,
                target: &target(),
                now: NOW,
                asked,
                complete: &[],
                skipped: &[],
            };
            plan_of(&input, of).due.len()
        };
        assert_eq!(due(&[], addon), 0, "{addon}");
        assert_eq!(due(&[], "another"), 1, "{addon} alone is left out");
        assert_eq!(due(&[moved.id], addon), 1, "the user's own upload to {addon}");
    }
}
