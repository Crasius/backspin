use std::path::PathBuf;

use bsp_cloud::{CloudCopy, Objects};
use bsp_ipc::storage::message::status::MAX_FAILED_LISTED;
use bsp_model::addon::AddonId;
use bsp_model::clip::Sidecar;
use bsp_model::units::ByteSize;
use bsp_store::AppPaths;
use bsp_store::library::ClipFiles;
use bsp_store::library::clip_move::order::{self, Goes, Order};

use super::*;
use crate::copies::status::failed_clips;
use crate::copies::words::Kind;

const DAY: i64 = 86_400_000;
const NOW: WallTime = WallTime::from_unix_millis(1000 * DAY);

fn clip(id: u128, age_days: i64) -> ClipEntry {
    let mut sidecar: Sidecar = serde_json::from_str(
        r#"{"version":3,"id":"1","game":"cs2","game_name":"CS2","kind":"auto","created":1,
        "duration":10,"video":{"codec":"av1","width":1,"height":1,
        "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
    )
    .unwrap();
    sidecar.id = ClipId::from_u128(id);
    sidecar.created = WallTime::from_unix_millis(NOW.as_unix_millis() - age_days * DAY);
    ClipEntry {
        id: sidecar.id,
        modified: sidecar.created,
        sidecar,
        video_path: PathBuf::from(format!("clips/cs2/{id}.mp4")),
        sidecar_path: PathBuf::from(format!("clips/cs2/{id}.json")),
        size: ByteSize::from_mib(100),
        files: ClipFiles::default(),
    }
}

/// The plan of a bucket's copies.
fn new(paths: &AppPaths) -> Due {
    Due::new(Catalogue::of(paths), AddonId::cloud_s3(), Kind::Bucket.reads_again())
}

/// What is due over `entries` as a read at [`NOW`] would leave it, without the disk.
fn due_over(entries: &[ClipEntry], asked: &[ClipId], failed: &[FailedUpload]) -> Due {
    let mut due = new(&AppPaths::new(PathBuf::new(), PathBuf::new(), PathBuf::new()));
    due.asked = asked.to_vec();
    due.failed = failed.to_vec();
    let plan =
        due.plan_over(entries, &CloudSettings::default(), &TargetId::new("r2").unwrap(), NOW);
    due.read = Some(Read::of(entries, plan, NOW));
    due.stale = false;
    due
}

fn later(minutes: i64) -> WallTime {
    WallTime::from_unix_millis(NOW.as_unix_millis() + minutes * 60_000)
}

/// The app's trim replaced the video a moment ago; its ask does not wait for the video
/// to settle, the user's own "Upload now" on such a video does, and a stop or the upload's
/// end forgets that the video was complete.
#[test]
fn a_video_the_app_finished_writing_goes_at_once() {
    let id = ClipId::from_u128(1);
    let mut trimmed = clip(1, 40);
    trimmed.modified = NOW;
    let read = |due: &mut Due| {
        let target = TargetId::new("r2").unwrap();
        let plan = due.plan_over(&[trimmed.clone()], &CloudSettings::default(), &target, NOW);
        due.read = Some(Read::of(&[trimmed.clone()], plan, NOW));
    };
    let mut due = new(&AppPaths::new(PathBuf::new(), PathBuf::new(), PathBuf::new()));
    due.ask(id);
    read(&mut due);
    assert!(due.held(id) && due.next().is_none(), "the user's ask waits for the video");
    due.ask_complete(id);
    read(&mut due);
    assert_eq!(due.next().map(|entry| entry.id), Some(id), "the app's ask goes at once");
    due.ended(id, None);
    due.ask(id);
    read(&mut due);
    assert!(due.held(id), "the next ask is the user's again");
}

/// The user's upload of a multi-selection asks for every selected clip. An ask for a clip
/// that is up already, or whose video is not on this PC (no entry of the read), is used up at
/// the read, so the clip is not shown as queued for ever; the ask for a clip to send stays.
#[test]
fn an_ask_the_plan_has_nothing_for_is_used_up_at_the_read() {
    let target = TargetId::new("r2").unwrap();
    let (to_send, up, away) = (ClipId::from_u128(1), ClipId::from_u128(2), ClipId::from_u128(3));
    let mut uploaded = clip(2, 2);
    let copy = CloudCopy {
        beside: std::collections::BTreeMap::new(),
        sent: std::collections::BTreeMap::new(),
        objects: Objects::default(),
        target: target.clone(),
        object: "backspin/cs2/2.mp4".to_owned(),
        size: uploaded.size,
        file_modified: uploaded.modified,
        etag: "e".to_owned(),
        crc64nvme: None,
        uploaded: NOW,
        verified: true,
        left: Vec::new(),
    };
    uploaded.sidecar.copies.push(copy.into_copy("R2"));
    let entries = vec![clip(1, 2), uploaded];
    let mut due = new(&AppPaths::new(PathBuf::new(), PathBuf::new(), PathBuf::new()));
    for asked in [to_send, up, away] {
        due.ask_complete(asked);
    }
    let plan = due.plan_over(&entries, &CloudSettings::default(), &target, NOW);
    due.use_up(&plan);
    assert_eq!((due.asked(), due.complete.as_slice()), (&[to_send][..], &[to_send][..]));
    assert_eq!(plan.due.iter().map(|due| due.clip).collect::<Vec<_>>(), [to_send]);
}

#[test]
fn the_library_is_read_again_only_when_something_may_have_changed() {
    let unread = new(&AppPaths::new(PathBuf::new(), PathBuf::new(), PathBuf::new()));
    assert!(unread.wants_read(NOW), "never read");
    assert_eq!(unread.next_read(NOW), TimeSpan::from_secs(0));
    let mut due = due_over(&[clip(1, 40)], &[], &[]);
    assert!(!due.wants_read(later(1)));
    assert_eq!(due.next_read(later(1)), TimeSpan::from_secs(14 * 60), "the rest of 15 minutes");
    assert!(due.wants_read(later(15)));
    assert!(due.wants_read(WallTime::from_unix_millis(NOW.as_unix_millis() - 1)), "clock set back");
    due.ask(ClipId::from_u128(9));
    assert!(due.wants_read(later(1)), "the user asked for a clip");
    // A clip that turns a month old in five minutes: the plan names that moment.
    let mut young = clip(2, 30);
    young.sidecar.created =
        WallTime::from_unix_millis(young.sidecar.created.as_unix_millis() + 300_000);
    let due = due_over(&[young], &[], &[]);
    assert_eq!(due.next(), None);
    assert_eq!(due.next_read(NOW), TimeSpan::from_secs(300));
    assert!(!due.wants_read(later(4)) && due.wants_read(later(5)));
}

/// Regression: each storage held the whole library from one read to the next.
#[test]
fn between_two_reads_only_the_clips_that_are_due_are_held() {
    let ids = |due: &Due| due.clips().iter().map(|entry| entry.id.as_u128()).collect::<Vec<_>>();
    let mut due = due_over(&[clip(1, 1), clip(2, 50), clip(3, 1), clip(4, 90)], &[], &[]);
    assert_eq!(ids(&due), [4, 2], "the oldest first, none of the young ones");
    due.ended(ClipId::from_u128(4), None);
    assert_eq!(due.next().map(|entry| entry.id), Some(ClipId::from_u128(2)));
}

#[test]
fn an_ended_upload_drops_the_ask_and_keeps_a_failure_newest_first() {
    let (one, two) = (ClipId::from_u128(1), ClipId::from_u128(2));
    let mut due = due_over(&[clip(1, 40), clip(2, 50)], &[one], &[]);
    let failure =
        |clip, text: &str| FailedUpload { clip, reason: text.into(), retry_after: later(24 * 60) };
    due.ended(one, Some(failure(one, "The bucket said no.")));
    assert!(due.asked.is_empty() && due.stale, "the ask is used up; the plan is old");
    due.ended(two, Some(failure(two, "The file changed.")));
    assert_eq!(due.failed().iter().map(|failed| failed.clip).collect::<Vec<_>>(), [two, one]);
    due.ended(one, None);
    assert_eq!(due.failed().iter().map(|failed| failed.clip).collect::<Vec<_>>(), [two], "up now");
    for id in 10..10 + 2 * MAX_FAILED_LISTED as u128 {
        due.ended(ClipId::from_u128(id), Some(failure(ClipId::from_u128(id), "No.")));
    }
    assert_eq!(due.failed().len(), 2 * MAX_FAILED_LISTED + 1, "every one of them rests");
    let listed = failed_clips(due.failed());
    assert_eq!(listed.len(), MAX_FAILED_LISTED, "the list the status carries is bounded");
}

/// An asked clip goes up during a game, when the library is not read again after it.
/// The plan of the last read must not name it as the next clip once more, nor take the clip
/// behind it, due by its age, for one the user asked for.
#[test]
fn an_ended_clip_leaves_the_plan_without_a_new_read() {
    let (young, old) = (ClipId::from_u128(3), ClipId::from_u128(2));
    let mut due = due_over(&[clip(2, 90), clip(3, 2), clip(4, 1)], &[young], &[]);
    let next_asked = |due: &Due| due.queue().next().map(|(_, asked)| asked);
    assert_eq!(next_asked(&due), Some(true), "the asked clip is next");
    due.ended(young, None);
    assert_eq!(due.next().map(|entry| entry.id), Some(old), "the clip due by its age follows");
    assert_eq!(next_asked(&due), Some(false), "and it is not the user's");
    assert!(!due.stale, "the plan stands while clips are due: no read a clip");
    let asked = ClipId::from_u128(4);
    due.ask(asked);
    assert_eq!(next_asked(&due), Some(false), "asked, but not in the plan before the next read");
    due.stale = false;
    due.ended(old, None);
    assert!(due.next().is_none() && due.stale, "the plan's last clip: time to look again");
}

#[test]
fn a_failed_clip_is_skipped_by_the_plan_until_its_time() {
    let one = ClipId::from_u128(1);
    let failed = [FailedUpload { clip: one, reason: "No.".into(), retry_after: later(60) }];
    let due = due_over(&[clip(1, 40)], &[], &failed);
    assert_eq!(due.next(), None, "skipped");
    assert_eq!(due.next_read(NOW), TimeSpan::from_secs(15 * 60), "read again before the hour");
    assert!(!due.holds_back());
}

/// "Stop upload": a stopped clip is not due, by age or asked, until the user asks for it again.
#[test]
fn a_stopped_clip_waits_until_it_is_asked_for_again() {
    let entries = vec![clip(1, 40), clip(2, 90)];
    let mut due = due_over(&entries, &[ClipId::from_u128(2)], &[]);
    due.stop(ClipId::from_u128(2));
    assert_eq!(due.stopped(), [ClipId::from_u128(2)]);
    let replanned = |due: &Due| {
        let plan =
            due.plan_over(&entries, &CloudSettings::default(), &TargetId::new("r2").unwrap(), NOW);
        plan.due.iter().map(|due| due.clip).collect::<Vec<_>>()
    };
    assert_eq!(replanned(&due), [ClipId::from_u128(1)], "neither by age nor as asked");
    due.ask(ClipId::from_u128(2));
    assert_eq!(due.stopped(), &[] as &[ClipId]);
    assert_eq!(replanned(&due).first(), Some(&ClipId::from_u128(2)), "asked again, it goes first");
}

/// Bring back moves a clip, so no copy in its sidecar keeps the plan off it any more. A clip the
/// user brought back is not due by its age, however old it is; the clips beside it are; the user's
/// "Upload now" takes it.
#[test]
fn a_clip_brought_back_is_not_due_by_its_age() {
    let mut back = clip(2, 90);
    back.sidecar.brought_back = true;
    let entries = vec![clip(1, 40), back];
    let (back, other) = (ClipId::from_u128(2), ClipId::from_u128(1));
    let planned =
        |due: &Due| due.queue().map(|(entry, asked)| (entry.id, asked)).collect::<Vec<_>>();
    assert_eq!(planned(&due_over(&entries, &[], &[])), [(other, false)], "left alone");
    let asked = due_over(&entries, &[back], &[]);
    assert_eq!(planned(&asked), [(back, true), (other, false)], "the user's own upload");
}

/// The user's "Upload to ..." on a clip brought back clears the mark in its sidecar, at the
/// read that finds the asked clip: from then on the clip is under the automatic upload and
/// retention again. A clip brought back that nobody asked for keeps its mark.
#[test]
fn the_owners_upload_clears_the_mark_of_a_clip_brought_back() {
    let dir = std::env::temp_dir().join(format!("bsp-copies-due-mark-{}", std::process::id()));
    let _absent = std::fs::remove_dir_all(&dir);
    let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
    std::fs::create_dir_all(paths.clips_dir()).unwrap();
    let written = |id: u128| {
        let video = paths.clips_dir().join(format!("{id}.mp4"));
        std::fs::write(&video, b"video").unwrap();
        let mut sidecar = clip(id, 90).sidecar;
        sidecar.brought_back = true;
        library::write_new(&Catalogue::of(&paths), &sidecar, &video).unwrap()
    };
    let (asked, left) = (written(1), written(2));
    let marked =
        |entry: &ClipEntry| library::read_entry(&entry.video_path).unwrap().sidecar.brought_back;
    let mut due = new(&paths);
    let target = TargetId::new("r2").unwrap();
    due.read(&CloudSettings::default(), &target, NOW);
    assert!(due.next().is_none() && marked(&asked), "both brought back: nothing is due");
    due.ask(asked.id);
    due.read(&CloudSettings::default(), &target, NOW);
    assert_eq!(
        due.queue().map(|(entry, by_hand)| (entry.id, by_hand)).collect::<Vec<_>>(),
        [(asked.id, true)]
    );
    assert!(!marked(&asked), "the user's upload cleared the mark on the disk");
    assert!(marked(&left), "the clip nobody asked for keeps it");
    let _cleaned = std::fs::remove_dir_all(&dir);
}

/// A clip that is moved between two places is the move's: its age does not send it, an ask does.
#[test]
fn a_clip_on_its_way_to_another_place_goes_only_when_asked_for() {
    let dir = std::env::temp_dir().join(format!("bsp-copies-due-move-{}", std::process::id()));
    let _absent = std::fs::remove_dir_all(&dir);
    let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
    for folder in [paths.clips_dir(), paths.local_dir()] {
        std::fs::create_dir_all(folder).unwrap();
    }
    for id in [1, 2] {
        let video = paths.clips_dir().join(format!("{id}.mp4"));
        std::fs::write(&video, b"video").unwrap();
        let mut sidecar = clip(id, 90).sidecar;
        sidecar.brought_back = id == 1;
        library::write_new(&Catalogue::of(&paths), &sidecar, &video).unwrap();
    }
    let video = paths.clips_dir().join("1.mp4");
    let (moved, other) = (ClipId::from_u128(1), ClipId::from_u128(2));
    let (from, to) = (AddonId::new("share").unwrap(), Goes::Place(AddonId::cloud_s3()));
    let order = Order::new(from, to, true, vec![(moved, 5)]);
    order::save(&paths.clip_move_file(), Some(&order)).unwrap();
    let mut due = new(&paths);
    let target = TargetId::new("r2").unwrap();
    let planned = |due: &mut Due| {
        due.read(&CloudSettings::default(), &target, NOW);
        due.queue().map(|(entry, by_hand)| (entry.id, by_hand)).collect::<Vec<_>>()
    };
    assert_eq!(planned(&mut due), [(other, false)]);
    due.ask(moved);
    assert_eq!(planned(&mut due), [(moved, true), (other, false)]);
    let marked = library::read_entry(&video).unwrap().sidecar.brought_back;
    assert!(marked, "the move goes on: the video they brought back stays");
    let _cleaned = std::fs::remove_dir_all(&dir);
}
