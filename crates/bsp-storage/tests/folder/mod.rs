//! The network share's game clause, on a temp folder: while the recorder reports a game, the storage
//! moves no clip by itself and writes nothing to the share; a minute after the game ends the due clip
//! goes, is proven by reading it back and is recorded in its sidecar under the share's id, with the
//! video kept on this PC. The minutes pass a second of the clock at a time, each step waiting for the
//! storage's rest after the recorder's report; the clip's copy is read once the storage said the clip
//! changed.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use backspin_contract::storage::{Age, AgeUnit, Check, Folder, Rules, Storage as Said};
use bsp_ipc::StorageEvent;
use bsp_ipc::storage::message::action::UPLOAD_NOW;
use bsp_ipc::storage::message::status::Activity;
use bsp_ipc::storage::message::{FromStorage, ToStorage};
use bsp_model::stats::RecorderState;

use crate::support::{NoSigns, OWN, Rig, in_game, videos_in};

/// The share is a tested temp folder, and a week-old clip is due by its age; a game runs.
fn rig() -> (Rig, PathBuf) {
    let rig = Rig::new("network-share", Arc::new(NoSigns));
    let share = rig.dir.join("nas");
    let folder = Folder { path: share.display().to_string(), ..Folder::default() };
    let rules = Rules { after: Age { count: 1, unit: AgeUnit::Days }, ..Rules::default() };
    rig.storage().declare(Some(Said { rules, ..Said::new("Network share (NAS)", folder) }));
    rig.recorder.heard(&rig.clock);
    rig.until(|state| matches!(state.check, Check::Passed { .. }));
    (rig, share)
}

/// Every file under `folder`, as paths.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(folder) else { return Vec::new() };
    let paths = read.flatten().map(|entry| entry.path());
    paths.flat_map(|path| if path.is_dir() { files_in(&path) } else { vec![path] }).collect()
}

fn clip_of(rig: &Rig) -> String {
    let sidecar = fs::read(rig.video.with_extension("json")).expect(OWN);
    let sidecar: bsp_model::clip::Sidecar = serde_json::from_slice(&sidecar).expect(OWN);
    sidecar.id.to_string()
}

fn is_copied(event: &StorageEvent, clip: &str) -> bool {
    matches!(event, StorageEvent::Notice(FromStorage::ClipChanged { clip: changed }) if changed == clip)
}

/// Blocks until the storage said that the clip changed.
fn until_copied(events: &Receiver<StorageEvent>, clip: &str) {
    while !is_copied(&events.recv().expect("the clip is copied"), clip) {}
}

#[test]
fn net_while_a_game_is_reported_nothing_moves_and_after_it_the_clip_goes_proven() {
    let (rig, share) = rig();
    let (_app, events) = rig.app();

    // Two clock minutes of a game: nothing on the share.
    rig.recorder.walk(&rig.clock, &in_game(), 120);
    assert_eq!(files_in(&share), Vec::<PathBuf>::new(), "nothing moves while a game runs");

    // The game ends: once a minute passed without a game the clip goes, proven and recorded.
    rig.recorder.walk(&rig.clock, &RecorderState::WaitingForGame, 61);
    until_copied(&events, &clip_of(&rig));
    let copy = rig.copy().expect("the copy is recorded in the sidecar");
    assert!(copy.stands_for_video, "the copy was proven by reading it back");
    assert!(rig.video.exists(), "the video stays on this PC with Keep");
    let on_share = files_in(&share);
    let held = on_share.iter().find(|path| path.extension().is_some_and(|ext| ext == "mp4"));
    assert_eq!(fs::read(held.expect("the video is on the share")).unwrap(), rig.bytes);
    assert!(
        on_share.iter().all(|path| !path.to_string_lossy().contains(".bsppart")),
        "no temp file stays: {on_share:?}"
    );
}

/// The library is not read again while a game runs: a clip the user sends by hand is copied once,
/// not in every round.
#[test]
fn net_in_a_game_a_clip_sent_by_hand_is_copied_once() {
    let (mut rig, _share) = rig();
    let (app, events) = rig.app();
    let clip = clip_of(&rig);
    let action = UPLOAD_NOW.to_owned();
    app.send(&ToStorage::Invoke { job: 1, action, clip: Some(clip.clone()) }).unwrap();
    until_copied(&events, &clip);
    assert!(rig.copy().is_some());
    rig.recorder.walk(&rig.clock, &in_game(), 5);
    app.send(&ToStorage::QueryStatus).unwrap();
    let mut after = Vec::new();
    let doing = loop {
        let event = events.recv().expect("the storage answers");
        let doing = match &event {
            StorageEvent::Notice(FromStorage::Status(status)) => Some(status.activity),
            _ => None,
        };
        after.push(event);
        if let Some(doing) = doing.filter(|doing| *doing == Activity::Waiting) {
            break doing;
        }
    };
    rig.stop();
    after.extend(events.try_iter());
    assert_eq!(after.iter().filter(|event| is_copied(event, &clip)).count(), 0, "copied again");
    assert_eq!(doing, Activity::Waiting, "nothing starts again");
}

/// The video of a clip was cut anew, and it goes again: under a name of its own, so the copy before
/// is whole until the new one is proven and recorded, and then that one goes. Another PC's file that
/// has the first name since stays, and the user reads that once the storage has sent what is left to send.
#[test]
fn a_new_version_of_a_clip_has_a_name_of_its_own_and_the_old_one_goes() {
    for is_taken in [false, true] {
        let (mut rig, share) = rig();
        let (app, events) = rig.app();
        let clip = clip_of(&rig);
        let upload = || {
            let action = UPLOAD_NOW.to_owned();
            app.send(&ToStorage::Invoke { job: 1, action, clip: Some(clip.clone()) }).unwrap();
            until_copied(&events, &clip);
        };
        upload();
        let first = videos_in(&share).remove(0);
        let name = |file: &str| first.with_file_name(file);
        assert_eq!((fs::read(&first).unwrap(), &first), (rig.bytes.clone(), &name("clip.mp4")));
        if is_taken {
            fs::write(name("clip.mp4"), b"theirs").unwrap();
        }
        rig.recut(b"cut anew");
        upload();
        let mut videos = videos_in(&share);
        videos.sort();
        assert_eq!(fs::read(name("clip (2).mp4")).unwrap(), b"cut anew");
        assert_eq!(videos.len(), if is_taken { 2 } else { 1 }, "{videos:?}");
        assert_eq!(name("clip.json").exists(), is_taken, "what is beside theirs stays too");
        assert!(name("clip (2).json").exists());
        let copy = rig.copy().unwrap();
        assert_eq!(copy.detail.get("left").is_some(), is_taken, "{:?}", copy.detail);
        if is_taken {
            rig.recorder.walk(&rig.clock, &RecorderState::WaitingForGame, 61);
            let state = rig.until(|state| state.failed.is_some());
            assert!(state.failed.unwrap().because.contains("earlier version of this clip"));
            assert!(rig.copy().unwrap().detail.get("left").is_none(), "and never again");
        }
        assert!(rig.copy().unwrap().stands_for_video);
        rig.stop();
    }
}

/// The app switches its language while a clip waits: the status that stands says its reason in the
/// new one, without a word from the recorder, and in English again after the switch back.
#[test]
fn a_switch_of_the_apps_language_says_the_standing_status_anew() {
    let (rig, _share) = rig();
    let (app, events) = rig.app();
    let until = |reason: &str| {
        loop {
            match events.recv().expect("the storage runs") {
                StorageEvent::Notice(FromStorage::Status(status))
                    if status.waits_for.as_deref() == Some(reason) =>
                {
                    break;
                }
                StorageEvent::Notice(_other) => {}
                other @ StorageEvent::Disconnected(_) => {
                    panic!("no status says {reason:?}: {other:?}")
                }
            }
        }
    };
    app.send(&ToStorage::QueryStatus).unwrap();
    until("A game is running.");
    app.send(&ToStorage::SetLanguage { tag: "de".to_owned() }).unwrap();
    until("Ein Spiel läuft.");
    app.send(&ToStorage::SetLanguage { tag: "en".to_owned() }).unwrap();
    until("A game is running.");
}
