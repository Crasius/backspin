//! A move as the user sees it go, wait, hold, stop and go on (`super::crew`, `super::way`), between two
//! places in memory and to this PC and a folder. The clock is the test's: nothing passes by itself.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, OnceLock};

use bsp_cloud::target::fake::{Call, FakeTarget};
use bsp_cloud::target::{Problem, Recorded, RemoteRef, Target as _, TargetError};
use bsp_cloud::{CloudCopy, Objects, TargetId};
use bsp_media::test_support::TempDir;
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, Timestamp, WallTime};
use bsp_model::units::ByteSize;
use bsp_store::AppPaths;
use bsp_store::library::clip_move::order::{Goes, Order, Out, Stand};
use bsp_store::library::{ClipEntry, CopyPatch, patch_copy, read_listed};

use super::rig::{Bucket, addon, new_clip, sidecar};
use super::{Board, Carrier, Shown, Tools};
use crate::pacing::{Pacing, Steps};

const PART: u64 = 1000;

/// Clips in a bucket in memory, and another one beside it.
struct Town {
    dir: TempDir,
    paths: AppPaths,
    board: Arc<Board>,
    steps: Arc<Steps>,
    x: Arc<FakeTarget>,
    y: Arc<FakeTarget>,
    clips: Vec<(ClipId, PathBuf)>,
}

impl Town {
    /// `count` clips of one to three parts, only in X. Y is not there yet.
    fn new(name: &str, count: u32) -> Self {
        let dir = TempDir::new(name);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        let (x, y) = (Arc::new(FakeTarget::new()), Arc::new(FakeTarget::new()));
        fs::create_dir_all(paths.clips_dir().join("cs2")).unwrap();
        let clips = (0..count).map(|at| {
            let id = new_clip();
            let video = paths.clips_dir().join(format!("cs2/clip {at}.mp4"));
            fs::write(video.with_extension("json"), sidecar(id)).unwrap();
            let stored = x.put_object(&format!("cs2/clip {at}.mp4"), &bytes(at));
            let copy = CloudCopy {
                target: TargetId::new("x").unwrap(),
                object: stored.object,
                beside: std::collections::BTreeMap::new(),
                sent: std::collections::BTreeMap::new(),
                objects: Objects::default(),
                size: stored.stat.size,
                file_modified: WallTime::from_unix_millis(1_794_500_000_000),
                etag: stored.stat.etag,
                crc64nvme: stored.stat.crc64nvme,
                uploaded: WallTime::from_unix_millis(1_794_500_000_000),
                verified: true,
                left: Vec::new(),
            };
            let own = copy.into_copy_of(addon("x"), "x");
            patch_copy(&video.with_extension("json"), id, &CopyPatch::Record(own)).unwrap();
            (id, video)
        });
        let clips = clips.collect();
        let wall = WallTime::from_unix_millis(1_794_600_000_000);
        let steps = Steps::new(Timestamp::from_hns(1), wall);
        let own = Self { dir, paths, board: Arc::default(), steps, x, y, clips };
        own.comes("x", &own.x);
        own
    }

    /// The clip `at` is in Y as well, and its files say so.
    fn is_in_both(&self, at: usize) {
        let own = self.entry(at).sidecar.copies.remove(0);
        let mut copy = CloudCopy::of_addon(&own, "x").unwrap();
        let stored = self.y.put_object(&copy.object, &bytes(u32::try_from(at).unwrap()));
        copy.target = TargetId::new("y").unwrap();
        copy.object = stored.object;
        let own = CopyPatch::Record(copy.into_copy_of(addon("y"), "y"));
        let sidecar = self.clips[at].1.with_extension("json");
        patch_copy(&sidecar, self.clips[at].0, &own).unwrap();
    }

    /// Another PC with the same clips and the same storages.
    fn other_pc(&self, name: &str) -> Self {
        let dir = TempDir::new(name);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        fs::create_dir_all(paths.clips_dir().join("cs2")).unwrap();
        let clips = self.clips.iter().map(|(id, video)| {
            let own = paths.clips_dir().join("cs2").join(video.file_name().unwrap());
            fs::copy(video.with_extension("json"), own.with_extension("json")).unwrap();
            (*id, own)
        });
        let (clips, board) = (clips.collect(), Arc::default());
        let (steps, x, y) = (Arc::clone(&self.steps), Arc::clone(&self.x), Arc::clone(&self.y));
        let own = Self { dir, paths, board, steps, x, y, clips };
        own.comes("x", &own.x);
        own.comes("y", &own.y);
        own
    }

    fn end(&self, name: &'static str, target: &Arc<FakeTarget>) -> Bucket {
        let target = Arc::clone(target);
        let journals = self.dir.join("journals").join(name);
        Bucket::new(name, journals, Box::new(move || Arc::clone(&target) as _))
    }

    fn comes(&self, name: &'static str, target: &Arc<FakeTarget>) {
        self.board.comes(Arc::new(self.end(name, target)));
    }

    fn carrier(&self) -> (Carrier, Receiver<Option<Shown>>) {
        let (told, hears) = channel();
        let tools = Tools {
            paths: self.paths.clone(),
            clock: Arc::clone(&self.steps) as _,
            timing: Pacing::Stepped(Arc::clone(&self.steps)).timing(),
            board: Arc::clone(&self.board),
            free_space: |_folder| Ok(ByteSize::from_bytes(u64::MAX)),
            told: Box::new(move |shown| drop(told.send(shown))),
            changed: Box::new(drop),
        };
        (Carrier::cut_in(tools, ByteSize::from_bytes(PART)), hears)
    }

    fn order(&self, to: Goes) -> Order {
        let list = self.clips.iter().map(|(id, _)| (*id, 1)).collect();
        Order { from: addon("x"), to, delete: true, list, stand: Stand::Goes }
    }

    fn entry(&self, at: usize) -> ClipEntry {
        read_listed(&self.clips[at].1).unwrap()
    }

    /// The storages that have a checked copy of the clip `at`, by its files.
    fn held(&self, at: usize) -> Vec<String> {
        let copies = self.entry(at).sidecar.copies;
        copies.iter().filter(|own| own.stands_for_video).map(|own| own.addon.to_string()).collect()
    }
}

/// Whether the bytes of the clip `at` are in `target`.
fn is_in(target: &FakeTarget, at: usize) -> bool {
    let name = format!("cs2/clip {at}.mp4");
    let own = target.objects().into_iter().find(|own| own.ends_with(&name));
    own.and_then(|own| target.object(&own)) == Some(bytes(u32::try_from(at).unwrap()))
}

/// The bytes of the clip `at`: no two alike.
fn bytes(at: u32) -> Vec<u8> {
    let len = usize::try_from(PART).unwrap() * usize::try_from(at % 3).unwrap() + 700;
    (0_u32..).map(|own| (own * 7 + at).to_le_bytes()[0]).take(len).collect()
}

fn y() -> Goes {
    Goes::Place(addon("y"))
}

fn refused() -> TargetError {
    TargetError::new(Problem::KeysRefused, "the key is not valid")
}

/// The next word of the carrier that `is_it`.
fn until(hears: &Receiver<Option<Shown>>, is_it: impl Fn(&Shown) -> bool) -> Shown {
    hears.iter().flatten().find(is_it).unwrap()
}

#[test]
fn a_move_waits_for_a_storage_that_is_not_there_and_goes_on_once_it_is() {
    let town = Town::new("carry-waits", 5);
    let (carrier, hears) = town.carrier();
    carrier.start(town.order(y())).unwrap();
    let waits = until(&hears, |shown| shown.waits.is_some());
    assert_eq!((waits.done, waits.stand, waits.under_way.len()), (0, Stand::Goes, 0));
    town.comes("y", &town.y);
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.done, shown.stand, shown.waits), (5, Stand::Ended, None));
    for at in 0..5 {
        assert_eq!(town.held(at), ["y"]);
        assert!(is_in(&town.y, at) && !is_in(&town.x, at));
    }
    assert!(!town.paths.clips_dir().join("cs2/clip 0.mp4").exists(), "no video came here");
}

/// The user switches a storage off in the middle: nothing fails, and the move goes on once it is back.
#[test]
fn a_storage_that_goes_in_the_middle_is_waited_for() {
    let town = Town::new("carry-gone", 9);
    town.comes("y", &town.y);
    let board = Arc::clone(&town.board);
    town.y.meanwhile(Call::Finish, move |_y| board.goes(&addon("y")));
    let (carrier, hears) = town.carrier();
    carrier.start(town.order(y())).unwrap();
    let waits = until(&hears, |shown| shown.waits.is_some() && shown.under_way.is_empty());
    assert_eq!((waits.stand, waits.failed.len()), (Stand::Goes, 0));
    town.comes("y", &town.y);
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.done, shown.stand, shown.failed.len()), (9, Stand::Ended, 0));
    assert!((0..9).all(|at| town.held(at) == ["y"] && is_in(&town.y, at)));
    assert_eq!(town.x.objects().len(), 0);
}

/// The storage the user has to do something about holds the move, and what went stays.
#[test]
fn what_only_the_user_can_end_holds_the_move_until_they_go_on() {
    let town = Town::new("carry-holds", 6);
    town.comes("y", &town.y);
    town.y.fail_next(Call::Begin, 1, &refused());
    let (carrier, _hears) = town.carrier();
    carrier.start(town.order(y())).unwrap();
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert!(matches!(shown.stand, Stand::Holds(_)), "{shown:?}");
    assert_eq!(shown.failed.len(), 0, "no clip is to blame");
    carrier.go_on();
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.done, shown.stand), (6, Stand::Ended));
    assert!((0..6).all(|at| town.held(at) == ["y"] && is_in(&town.y, at)));
}

/// A stop in the very moment a delete is asked for: every clip is whole at one of the two, its files say
/// where, and the move goes on from there.
#[test]
fn a_stop_right_at_a_delete_leaves_every_clip_whole() {
    let town = Town::new("carry-stops", 8);
    town.comes("y", &town.y);
    let own = Arc::<OnceLock<Carrier>>::default();
    let stops = Arc::clone(&own);
    town.x.meanwhile(Call::Delete, move |_x| {
        if let Some(carrier) = stops.get() {
            carrier.stop();
        }
    });
    let (carrier, _hears) = town.carrier();
    let carrier = own.get_or_init(|| carrier);
    carrier.start(town.order(y())).unwrap();
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.stand, shown.failed.len()), (Stand::Stopped, 0));
    for at in 0..8 {
        let is_there = is_in(&town.x, at) || is_in(&town.y, at);
        assert!(is_there, "clip {at} is lost");
        if town.held(at).contains(&"y".to_owned()) {
            assert!(is_in(&town.y, at), "clip {at} names a copy that is not there");
        }
        let (held, left) = (town.held(at), town.entry(at).sidecar.moved_from);
        assert_eq!(
            left.is_empty(),
            held.contains(&"x".to_owned()),
            "clip {at}: {held:?}, {left:?}"
        );
    }
    carrier.go_on();
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.done, shown.stand), (8, Stand::Ended));
    assert!((0..8).all(|at| town.held(at) == ["y"] && is_in(&town.y, at)));
    assert_eq!(town.x.objects().len(), 0);
}

/// One clip whose copy is gone at X fails with its reason; one that left the library is nobody's.
#[test]
fn a_clip_that_does_not_go_is_told_and_the_others_go() {
    let town = Town::new("carry-fails", 6);
    town.comes("y", &town.y);
    let lost = town.x.objects().into_iter().find(|own| own.ends_with("clip 2.mp4")).unwrap();
    let stat = town.x.stat(&RemoteRef::named(lost.clone())).unwrap();
    town.x.delete(&Recorded { object: lost, stat }).unwrap();
    fs::remove_file(town.clips[4].1.with_extension("json")).unwrap();
    let (carrier, _hears) = town.carrier();
    carrier.start(town.order(y())).unwrap();
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.done, shown.stand), (5, Stand::Ended), "{:?}", shown.failed);
    let failed: Vec<ClipId> = shown.failed.iter().map(|(clip, _)| *clip).collect();
    assert_eq!(failed, [town.clips[2].0]);
    assert_eq!(town.held(2), ["x"], "its files still name what X had");
    assert!([0, 1, 3, 5].iter().all(|at| town.held(*at) == ["y"]));
}

/// To this PC the video stays, marked so that no limit of Storage takes it.
#[test]
fn clips_that_come_to_this_pc_stay_there() {
    let town = Town::new("carry-here", 4);
    let (carrier, _hears) = town.carrier();
    carrier.start(town.order(Goes::Out(Out::ThisPc {}))).unwrap();
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.done, shown.stand), (4, Stand::Ended), "{:?}", shown.failed);
    for at in 0..4 {
        assert_eq!(fs::read(&town.clips[at].1).unwrap(), bytes(u32::try_from(at).unwrap()));
        let sidecar = town.entry(at).sidecar;
        assert!(sidecar.brought_back && sidecar.copies.is_empty(), "{sidecar:?}");
    }
    assert_eq!(town.x.objects().len(), 0);
}

/// A video that was on its way when the move stopped is gone on with, and nothing of it stays behind.
#[test]
fn a_video_that_was_half_here_goes_on() {
    let town = Town::new("carry-half", 1);
    let own = Arc::<OnceLock<Carrier>>::default();
    let stops = Arc::clone(&own);
    town.x.meanwhile(Call::Read, move |_x| {
        if let Some(carrier) = stops.get() {
            carrier.stop();
        }
    });
    let (carrier, _hears) = town.carrier();
    let carrier = own.get_or_init(|| carrier);
    let map = town.dir.join(&format!("journals/x/{}-down.json", town.clips[0].0));
    carrier.start(town.order(Goes::Out(Out::ThisPc {}))).unwrap();
    carrier.rest();
    assert_eq!(carrier.shown().unwrap().stand, Stand::Stopped);
    assert!(map.exists() && !town.clips[0].1.exists());
    carrier.go_on();
    carrier.rest();
    assert_eq!(carrier.shown().unwrap().stand, Stand::Ended);
    assert_eq!(fs::read(&town.clips[0].1).unwrap(), bytes(0));
    let there = fs::read_dir(town.clips[0].1.parent().unwrap()).unwrap();
    let mut there: Vec<_> = there.map(|own| own.unwrap().file_name()).collect();
    there.sort();
    assert_eq!((map.exists(), there), (false, vec!["clip 0.json".into(), "clip 0.mp4".into()]));
}

/// Into a folder the clip goes with its files, and leaves the library once X's copy is gone.
#[test]
fn clips_that_go_into_a_folder_leave_the_library() {
    let town = Town::new("carry-folder", 4);
    let folder = town.dir.join("disk");
    fs::create_dir_all(&folder).unwrap();
    let (carrier, _hears) = town.carrier();
    carrier.start(town.order(Goes::Out(Out::Folder(folder.clone())))).unwrap();
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.done, shown.stand), (4, Stand::Ended), "{:?}", shown.failed);
    for at in 0..4 {
        let video = folder.join(format!("cs2/clip {at}.mp4"));
        assert_eq!(fs::read(&video).unwrap(), bytes(u32::try_from(at).unwrap()));
        let text = fs::read_to_string(video.with_extension("json")).unwrap();
        let there: Sidecar = serde_json::from_str(&text).unwrap();
        assert!(there.brought_back && there.copies.is_empty(), "{there:?}");
        assert!(!is_here(&town.clips[at].1), "clip {at} stays in the library");
    }
    assert_eq!(town.x.objects().len(), 0);
}

fn is_here(video: &Path) -> bool {
    video.exists() || video.with_extension("json").exists()
}

/// A copy somebody watches right now stays; the clip rests, and goes by the clock.
#[test]
fn a_copy_that_is_watched_is_asked_for_again_after_a_rest() {
    let town = Town::new("carry-rests", 1);
    let y_end = town.end("y", &town.y);
    let x_end = town.end("x", &town.x);
    x_end.watched.store(1, Ordering::SeqCst);
    town.board.comes(Arc::new(y_end));
    town.board.comes(Arc::new(x_end));
    let (carrier, hears) = town.carrier();
    carrier.start(town.order(y())).unwrap();
    let rests = until(&hears, |shown| shown.waits.is_some() && shown.under_way.is_empty());
    assert_eq!((rests.done, rests.stand, town.held(0).len()), (0, Stand::Goes, 2));
    town.steps.advance(TimeSpan::from_secs(30));
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.done, shown.stand, town.held(0)), (1, Stand::Ended, vec!["y".to_owned()]));
}

/// Two PCs know a clip at X and at Y and move it, each the other way, right when the first one is about
/// to delete: the second hears of it and waits, and the clip is whole at every moment.
#[test]
fn two_pcs_that_move_a_clip_past_each_other_do_not_lose_it() {
    let town = Town::new("carry-one-pc", 1);
    town.comes("y", &town.y);
    town.is_in_both(0);
    let other = town.other_pc("carry-other-pc");
    let (theirs, hears) = other.carrier();
    let theirs = Arc::new(theirs);
    let (starts, y_too) = (Arc::clone(&theirs), Arc::clone(&town.y));
    let back = Order { from: addon("y"), ..other.order(Goes::Place(addon("x"))) };
    town.x.meanwhile(Call::Delete, move |_x| {
        starts.start(back).unwrap();
        let waits = until(&hears, |shown| shown.waits.is_some() && shown.under_way.is_empty());
        assert_eq!((waits.done, waits.failed.len()), (0, 0));
        assert!(is_in(&y_too, 0), "the other PC deleted the copy the first one relies on");
    });
    let (carrier, _hears) = town.carrier();
    carrier.start(town.order(y())).unwrap();
    carrier.rest();
    assert_eq!(carrier.shown().unwrap().done, 1);
    assert!(is_in(&town.y, 0) && !is_in(&town.x, 0));
    // Its turn comes: X has nothing any more, so the clip goes there before Y's copy goes.
    town.steps.advance(TimeSpan::from_secs(30));
    theirs.rest();
    assert_eq!(theirs.shown().unwrap().done, 1);
    assert!(is_in(&town.x, 0) && !is_in(&town.y, 0));
    let names = [town.x.objects(), town.y.objects()].concat();
    assert!(!names.iter().any(|own| own.ends_with(".leaving")), "{names:?}");
}
