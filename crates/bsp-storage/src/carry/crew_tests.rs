//! A move as the user sees it go, wait, hold, stop and go on (`super::crew`, `super::way`), between two
//! places in memory and to this PC and a folder. The clock is the test's: nothing passes by itself.

use std::fs;
use std::os::windows::fs::OpenOptionsExt as _;
use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock};

use bsp_cloud::CloudCopy;
use bsp_cloud::target::fake::Call;
use bsp_cloud::target::{Recorded, RemoteRef, Target as _, TargetError};
use bsp_i18n::{Kept, kept, text};
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::settings::StorageSettings;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::ByteSize;
use bsp_store::library::clip_move::order::{self, Goes, Order, Out, Stand};
use bsp_store::library::{ClipEntry, read_entry};
use bsp_store::retention::{Limits, UsableAddons, plan};

use super::Carrier;
use super::rig::addon;
use super::town::{Town, bytes, is_here, is_in, refused, until, y};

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

/// Regression: beside a game the threads of a move ran on every processor, also the game's. Those of its
/// clips and of their parts ask the storage they leave where they may run.
#[test]
fn the_threads_of_a_move_ask_where_they_may_run() {
    let town = Town::new("carry-placed", 3);
    let x = town.end("x", &town.x);
    let placed = Arc::clone(&x.placed);
    town.board.comes(Arc::new(x));
    town.comes("y", &town.y);
    let (carrier, _hears) = town.carrier();
    carrier.start(town.order(y())).unwrap();
    carrier.rest();
    assert_eq!(carrier.shown().unwrap().done, 3);
    let placed = placed.lock().unwrap();
    assert!(
        ["bsp-carry-clip", "bsp-upload-part"].iter().all(|own| placed.contains_key(*own)),
        "{placed:?}"
    );
}

/// Regression: a video that is copied on this PC takes long, and its thread went on wherever it ran when the
/// copy began. It asks again with every block, also of what is read back.
#[test]
fn a_long_copy_of_a_move_asks_again_where_it_may_run() {
    let asked = [700, 9 << 20].map(|len| {
        let town = Town::new("carry-long", 1);
        let own = &town.clips[0].1;
        fs::write(own, vec![7; len]).unwrap();
        let entry = read_entry(own).unwrap();
        let stat = town.x.put_object("cs2/clip 0.mp4", &vec![7; len]).stat;
        let (size, etag, crc64nvme) = (stat.size, stat.etag, stat.crc64nvme);
        let copy = town.copy(0, "x").unwrap();
        let file_modified = entry.modified;
        town.records(0, "x", CloudCopy { size, etag, crc64nvme, file_modified, ..copy });
        let folder = town.dir.join("disk");
        fs::create_dir_all(&folder).unwrap();
        let x = town.end("x", &town.x);
        let placed = Arc::clone(&x.placed);
        town.board.comes(Arc::new(x));
        let (carrier, _hears) = town.carrier();
        carrier.start(town.order(Goes::Out(Out::Folder(folder.clone())))).unwrap();
        carrier.rest();
        let shown = carrier.shown().unwrap();
        assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
        assert_eq!(fs::metadata(folder.join("cs2/clip 0.mp4")).unwrap().len(), len as u64);
        placed.lock().unwrap()["bsp-carry-clip"]
    });
    assert_eq!(asked[1] - asked[0], 4, "two blocks more, there and back: {asked:?}");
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

/// To this PC the video stays: the limits of Storage are reached, and none of them takes it.
#[test]
fn clips_that_come_to_this_pc_stay_there() {
    let town = Town::new("carry-here", 4);
    let (carrier, _hears) = town.carrier();
    carrier.start(town.order(Goes::THIS_PC)).unwrap();
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.done, shown.stand), (4, Stand::Ended), "{:?}", shown.failed);
    assert_eq!(town.x.objects().len(), 0);
    let full = StorageSettings {
        auto_clip_budget: ByteSize::ZERO,
        max_age_days: Some(1),
        ..StorageSettings::default()
    };
    let (usable, moving) = (UsableAddons::from_ids(["x", "y"]), town.paths.clip_move_file());
    let limits = Limits { usable, moving, rule: String::new() };
    let entries: Vec<ClipEntry> = (0..4).map(|at| town.entry(at)).collect();
    let now = WallTime::from_unix_millis(1_794_600_000_000);
    assert_eq!(plan(&entries, &full, &limits.usable, now).remove, []);
    // A plan of the time before the move does not take them either.
    drop(limits.enforce(&town.library, &entries));
    for at in 0..4 {
        assert_eq!(fs::read(&town.clips[at].1).unwrap(), bytes(u32::try_from(at).unwrap()));
        let sidecar = town.entry(at).sidecar;
        assert!(sidecar.brought_back && sidecar.copies.is_empty(), "{sidecar:?}");
    }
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
    carrier.start(town.order(Goes::THIS_PC)).unwrap();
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
    for (at, clip) in town.clips.iter().enumerate() {
        let video = folder.join(format!("cs2/clip {at}.mp4"));
        assert_eq!(fs::read(&video).unwrap(), bytes(u32::try_from(at).unwrap()));
        let text = fs::read_to_string(video.with_extension("json")).unwrap();
        let there: Sidecar = serde_json::from_str(&text).unwrap();
        assert!(there.brought_back && there.copies.is_empty(), "{there:?}");
        assert!(!is_here(&clip.1), "clip {at} stays in the library");
    }
    assert_eq!(town.x.objects().len(), 0);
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

/// Regression: a clip that never got free had its move rest and try again for ever. After three rests that
/// brought nothing the move says why it stands, and goes on when the user asks for it.
#[test]
fn a_move_with_nothing_but_a_clip_that_never_gets_free_holds() {
    let town = Town::new("carry-no-use", 1);
    let (x, watched) = (Arc::new(town.end("x", &town.x)), u32::MAX);
    x.watched.store(watched, Ordering::SeqCst);
    town.board.comes(Arc::clone(&x) as _);
    town.comes("y", &town.y);
    let (carrier, hears) = town.carrier();
    carrier.start(town.order(y())).unwrap();
    let holds = until(&hears, |shown| {
        if shown.stand == Stand::Goes && shown.waits.is_some() && shown.under_way.is_empty() {
            town.steps.advance(TimeSpan::from_secs(600));
        }
        matches!(shown.stand, Stand::Holds(_))
    });
    let why = kept!("carry.no_use", why = Kept::from("It is watched."));
    assert_eq!((holds.done, holds.stand), (0, Stand::Holds(why)));
    assert_eq!(watched - x.watched.load(Ordering::SeqCst), 4, "its turn, and one after each rest");
    assert_eq!(town.held(0).len(), 2);
    x.watched.store(0, Ordering::SeqCst);
    carrier.rest();
    carrier.go_on();
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.done, shown.stand, town.held(0)), (1, Stand::Ended, vec!["y".to_owned()]));
}

/// Clips that end faster than the app is told come to it together, each of them once: a word costs the app a
/// look at its library.
#[test]
fn clips_that_end_fast_are_told_together() {
    let town = Town::new("carry-together", 24);
    town.comes("y", &town.y);
    let (carrier, hears) = town.carrier();
    carrier.start(town.order(y())).unwrap();
    carrier.rest();
    let told = std::mem::take(&mut *town.changed.lock().unwrap());
    let mut clips = told.concat();
    clips.sort_unstable();
    let mut all: Vec<_> = town.clips.iter().map(|(clip, _)| *clip).collect();
    all.sort_unstable();
    assert_eq!(clips, all);
    // The clock stands still, so nothing is due but the first word and the last ones.
    assert!(told.len() <= 3 && hears.try_iter().count() <= 6, "{} times", told.len());
}

/// The stop is on the disk before the clips under way end, so a program that ends with them stays stopped, and
/// a host that ends then does not take it back.
#[test]
fn a_stop_is_written_before_anything_ends() {
    let town = Town::new("carry-stop-written", 3);
    town.comes("y", &town.y);
    let (carrier, _hears) = town.carrier();
    let carrier = Arc::new(carrier);
    let file = town.paths.clip_move_file();
    let (stops, asks) = (Arc::downgrade(&carrier), file.clone());
    let (tells, told) = channel();
    town.x.meanwhile(Call::Delete, move |x| {
        let carrier = stops.upgrade().unwrap();
        carrier.stop();
        // The others may be at their own delete already.
        x.fail_next(Call::Delete, 1, &TargetError::stopped(text!("storage.call.delete")));
        tells.send(order::load(&asks).0.unwrap().stand).unwrap();
        // The host ends too.
        carrier.0.leave();
    });
    carrier.start(town.order(y())).unwrap();
    carrier.rest();
    assert_eq!(told.try_recv(), Ok(Stand::Stopped), "while the clips are still under way");
    assert_eq!(carrier.shown().unwrap().stand, Stand::Stopped);
    drop(carrier);
    let (next, _hears) = town.carrier();
    next.rest();
    let shown = next.shown().unwrap();
    assert_eq!(
        (shown.stand, order::load(&file).0.unwrap().stand),
        (Stand::Stopped, Stand::Stopped)
    );
    assert!(shown.done < 3 && !town.x.objects().is_empty(), "nothing went on by itself");
}

/// A stop that cannot be written says so instead of looking like one.
#[test]
fn a_stop_that_cannot_be_written_is_told() {
    let town = Town::new("carry-stop-unwritten", 1);
    town.comes("y", &town.y);
    let (carrier, _hears) = town.carrier();
    let carrier = Arc::new(carrier);
    let (stops, file) = (Arc::downgrade(&carrier), town.paths.clip_move_file());
    let held = Arc::<Mutex<Option<fs::File>>>::default();
    let holds = Arc::clone(&held);
    town.x.meanwhile(Call::Delete, move |_x| {
        // Another program has the file, so nothing takes its place.
        let own = fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
        *holds.lock().unwrap() = Some(own);
        stops.upgrade().unwrap().stop();
    });
    carrier.start(town.order(y())).unwrap();
    carrier.rest();
    let stand = carrier.shown().unwrap().stand;
    assert!(matches!(stand, Stand::Holds(_)), "{stand:?}");
    drop(held);
}

/// Windows gives a clip no thread: the clip waits for a rest as one whose failure may pass, and the move
/// neither hangs nor counts it as gone.
#[test]
fn a_clip_that_gets_no_thread_goes_later() {
    let town = Town::new("carry-no-thread", 1);
    town.comes("y", &town.y);
    town.starts_none.store(true, Ordering::SeqCst);
    let (carrier, hears) = town.carrier();
    carrier.start(town.order(y())).unwrap();
    let rests = until(&hears, |shown| shown.waits.is_some() && shown.under_way.is_empty());
    assert_eq!((rests.done, rests.stand, town.held(0)), (0, Stand::Goes, vec!["x".into()]));
    town.steps.advance(TimeSpan::from_secs(30));
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
}

/// While another PC moves clips at one of the two places the move waits and says so, and it begins by itself
/// once that one is done. Nothing of what they tell each other stays there.
#[test]
fn a_move_begins_once_another_pc_is_done() {
    let town = Town::new("carry-words", 2);
    let other = town.other_pc("carry-words-other");
    for own in [&town, &other] {
        own.board.comes(Arc::new(own.end("x", &own.x).telling(&own.x)));
        own.board.comes(Arc::new(own.end("y", &own.y).telling(&own.y)));
    }
    let (theirs, hears) = other.carrier();
    let theirs = Arc::new(theirs);
    let starts = Arc::clone(&theirs);
    let nothing = Order::new(addon("x"), Goes::THIS_PC, true, Vec::new());
    let (says, said) = channel();
    // The first clip's bytes: until then the words of this PC are there.
    town.x.meanwhile(Call::Read, move |_x| {
        starts.start(nothing).unwrap();
        says.send(until(&hears, |shown| shown.waits.is_some())).unwrap();
    });
    let (carrier, _hears) = town.carrier();
    carrier.start(town.order(y())).unwrap();
    carrier.rest();
    assert_eq!(carrier.shown().unwrap().done, 2);
    let waits = said.recv().unwrap();
    assert_eq!((waits.stand, waits.under_way.len()), (Stand::Goes, 0));
    town.steps.advance(TimeSpan::from_secs(60));
    theirs.rest();
    assert_eq!(theirs.shown().unwrap().stand, Stand::Ended);
    let names = [town.x.objects(), town.y.objects()].concat();
    assert!(!names.iter().any(|own| own.contains("backspin-move")), "{names:?}");
}
