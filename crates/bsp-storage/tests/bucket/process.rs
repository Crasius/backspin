//! The storage of a bucket at work, without a target that answers: one at a time, the start and the
//! end with what the add-on says, the wait reasons on the app's pipe, that the storage by itself
//! dials nothing before the recorder has said that no game runs, and that an upload and a Bring back
//! the user started by hand dial during a game. The target here is a loopback listener that counts
//! what it is offered; for the uploads side by side one that takes every upload and never answers it
//! (`holding`) and answers the sweep when the test lets it; for a selection's Bring backs one that
//! answers nothing until the test lets it (`silent`).
//!
//! The storage runs on a clock the test steps (`rig`, module doc): its own intervals are part of
//! what the tests check, and they pass in the moment the test steps over them. Before a test says
//! that nothing was dialled it waits for the storage's rest after the recorder's reports.

use std::path::Path;

use backspin_contract::storage::{Hours, Line, StorageOp};
use bsp_cloud::beside::INPUT;
use bsp_cloud::gate::WaitReason;
use bsp_cloud::settings::LineMeasurement;
use bsp_cloud::target::Recorded;
use bsp_cloud::target::s3::store::{Act, Asked, Reply, Store, Ways};
use bsp_cloud::{CloudCopy, Objects};
use bsp_ipc::storage::message::action::{
    BRING_BACK, CHECK_COPY, DELETE_REMOTE, REMOVE_FROM_PC, UPLOAD_NOW,
};
use bsp_ipc::storage::message::slot::{ClipSlot, Phase};
use bsp_ipc::storage::message::status::Activity;
use bsp_ipc::storage::message::{ClipOffer, FromStorage, Outcome, ToStorage};
use bsp_model::ids::ClipId;
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock, TimeSpan, WallTime, utc_offset_minutes};
use bsp_model::units::{Bitrate, ByteSize};
use bsp_storage::testing::in_game;

use crate::holding::Holding;
use crate::rig::{
    FakeApp, Rig, Untouched, checked, open_the_gates, place, quiet, recorder as recorder_at, steps,
    walk,
};
use crate::silent::Silent;

/// How long the storage waits before it looks for a recorder again.
const RECONNECT: TimeSpan = TimeSpan::from_secs(5);
const SECOND: TimeSpan = TimeSpan::from_secs(1);

#[test]
fn the_uploader_ends_itself_while_the_add_on_is_off_or_has_no_target() {
    let rig = Rig::new("off");
    assert_eq!(rig.begin(&steps()).ends(), [], "the add-on said nothing: off");
    let serving = rig.serve(&steps(), &rig.cloud(place("", "", ""), None));
    let app = FakeApp::connect(&rig, &serving);
    serving.declare(None);
    serving.until(|state| state.is_none());
    app.closed();
}

/// The user sets up the first target on the add-on's page: without one the storage stays while the
/// add-on says that it is on, and says what is missing.
#[test]
fn without_a_target_the_add_on_stays_while_an_app_is_connected() {
    let rig = Rig::new("staying");
    let steps = steps();
    let serving = rig.serve(&steps, &rig.cloud(place("", "", ""), None));
    let app = FakeApp::connect(&rig, &serving);
    app.waits_for(WaitReason::NoTarget.text());
    steps.walk(SECOND, 7, || 0);
    app.send(&ToStorage::QueryStatus);
    app.status(|_still_here| true);
    drop(serving);
    app.closed();
}

/// The app switches its language while nothing else happens: the reason that stands is said in the
/// new one at once, and in English again after the switch back.
#[test]
fn a_switch_of_the_apps_language_says_the_standing_reason_anew() {
    let rig = Rig::new("language");
    let serving = rig.serve(&steps(), &rig.cloud(place("", "", ""), None));
    let app = FakeApp::connect(&rig, &serving);
    app.waits_for("No cloud target is set up.");
    app.send(&ToStorage::SetLanguage { tag: "de".to_owned() });
    app.waits_for("Es ist kein Cloud-Ziel eingerichtet.");
    app.send(&ToStorage::SetLanguage { tag: "en".to_owned() });
    app.waits_for("No cloud target is set up.");
}

#[test]
fn a_second_uploader_steps_aside_and_the_first_ends_on_shutdown() {
    let rig = Rig::new("instance");
    let target = Untouched::listen();
    let cloud = rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false)));
    let first = rig.serve(&steps(), &cloud);
    let app = FakeApp::connect(&rig, &first);
    let status = app.waits_for(WaitReason::KeysMissing.text());
    assert_eq!(status.activity, Activity::Waiting, "it stays and says what is missing");
    let second = rig.serve(&steps(), &cloud);
    assert_eq!(second.ends(), [], "two may look after one place; one of the two steps aside");
    rig.store_keys("test-access", "test-secret-0001");
    first.secrets_changed();
    app.waits_for(WaitReason::NoRecorder.text());
    drop(first);
    app.closed();
    assert_eq!(target.connections(), 0);
}

#[test]
fn nothing_is_dialled_without_the_recorders_word_and_the_app_reads_why() {
    let rig = Rig::new("reasons");
    let target = Untouched::listen();
    rig.store_keys("test-access", "test-secret-0001");
    let cloud = rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false)));
    let steps = steps();
    let now = steps.wall_now();
    rig.clip("old", 1, 4096, 40, now);
    rig.clip("young", 2, 4096, 1, now);
    let uploader = rig.serve(&steps, &cloud);
    let app = FakeApp::connect(&rig, &uploader);

    // No recorder: nothing is read, nothing is dialled.
    let status = app.waits_for(WaitReason::NoRecorder.text());
    assert_eq!((status.activity, status.in_flight), (Activity::Waiting, None));
    steps.walk(SECOND, 2, || 0);
    assert_eq!(target.connections(), 0, "no recorder means no connection at all");

    // A recorder with a game: found at the next reconnect, and still nothing.
    let recorder = recorder_at(&rig, in_game());
    steps.advance(RECONNECT);
    app.waits_for(WaitReason::Game.text());
    recorder.asks();
    for _second in 0..3 {
        steps.advance(SECOND);
        recorder.report();
        steps.wait_rest(recorder.reports());
    }
    assert_eq!(recorder.asks(), 0, "during a game the uploader asks the recorder nothing");

    // The game ends: the library is read, the minute without a game begins.
    recorder.says(&RecorderState::WaitingForGame);
    let status = app.status(|status| {
        status.waits_for.as_deref() == Some(WaitReason::AfterGame.text()) && status.waiting == 1
    });
    assert_eq!(status.activity, Activity::Waiting, "the one clip older than a month waits");

    // A pause and a resume act in the round right after their message: the clock stands
    // still meanwhile, so no tick of the uploader's could have brought the change.
    app.send(&ToStorage::Pause);
    let status = app.status(|status| status.activity == Activity::Paused);
    assert_eq!(status.waits_for.as_deref(), Some(WaitReason::Paused.text()));
    app.send(&ToStorage::Resume);
    app.status(|status| status.activity == Activity::Waiting);

    // A game starts again: the reason follows the recorder's report at once.
    recorder.says(&in_game());
    app.waits_for(WaitReason::Game.text());

    // "Measure again" during the game: the measurement waits for the game gate as a clip does.
    uploader.ask(StorageOp::Measure).unwrap();
    app.send(&ToStorage::QueryStatus);
    let asked = app.status(|status| status.waits_for.is_some());
    assert_eq!(asked.waits_for.as_deref(), Some(WaitReason::Game.text()));
    let state = uploader.until(|state| state.is_some_and(|state| state.speed.asks == 1)).unwrap();
    assert_eq!(state.speed.found, None, "{asked:?}");

    // The add-on is switched off: the storage ends at its word, the clock standing still.
    uploader.declare(None);
    uploader.until(|state| state.is_none());
    assert_eq!(target.connections(), 0, "never a minute without a game: never dialled");
}

/// Blocks until the slot of `clip` is one `wanted` holds for.
pub(crate) fn slot_of(app: &FakeApp, clip: ClipId, wanted: impl Fn(&ClipSlot) -> bool) {
    let clip = clip.to_string();
    app.message(|message| match message {
        FromStorage::Slots(slots) => {
            slots.into_iter().find(|slot| slot.clip == clip && wanted(slot))
        }
        _ => None,
    });
}

/// "Upload now" passes the game gate, the hours and the quiet line, which hold only the
/// automatic uploads (otherwise a card says "Waiting" for minutes on a line that never stays
/// quiet for 30 s, and a running game holds back an upload the user started). While the
/// recorder reports a game, the clip due by its age waits and nothing is dialled; the clip the
/// user asks for starts and the target is dialled.
#[test]
fn an_upload_by_hand_starts_during_a_game_and_outside_the_hours() {
    let rig = Rig::new("by-hand");
    let target = Untouched::listen();
    rig.store_keys("test-access", "test-secret-0001");
    let steps = steps();
    let now = steps.wall_now();
    // One window, ten hours from now: the hours are closed for the whole test.
    let local = now.with_offset_minutes(utc_offset_minutes()).as_unix_millis();
    let minute = u16::try_from(local.rem_euclid(86_400_000) / 60_000).unwrap();
    let (start, end) = ((minute + 600) % 1440, (minute + 601) % 1440);
    // A measurement that is not wanted again, and the lowest threshold there is (20 % of the
    // slowest line).
    let measured = LineMeasurement { at: now, interface: 0, upload: Bitrate::from_mbps(100) };
    let place = place(&target.endpoint, "clips", "");
    let mut cloud = rig.cloud_measured(place, Some(checked(false)), Some(measured));
    let hours = vec![Hours { from: start, to: end, ..Hours::default() }];
    cloud.line = Some(Line { speed: Some(Line::SPEED.0), hours, ..Line::default() });
    rig.clip("old", 2, 4096, 40, now);
    let young = Rig::sidecar(&rig.clip("young", 1, 4096, 1, now)).id;
    let recorder = recorder_at(&rig, in_game());
    let uploader = rig.serve(&steps, &cloud);
    let app = FakeApp::connect(&rig, &uploader);
    recorder.heard(&steps);
    app.send(&ToStorage::Watch { on: true });

    // By itself the add-on waits: the hours come before the recorder is asked.
    app.waits_for(WaitReason::OutsideHours.text());
    steps.walk(SECOND, 1, || recorder.reports());
    assert_eq!(target.connections(), 0, "nothing dialled by itself");

    // The user's clip starts during the game, outside the hours and without looking at the
    // line, and the target is dialled.
    app.invoke(UPLOAD_NOW, Some(young));
    slot_of(&app, young, |slot| slot.phase == Some(Phase::Going));
    target.accepted.wait_for(1);
    recorder.report();
    uploader.ends();
}

/// Records a verified copy on the rig's target in the sidecar of the clip at `video`, as an
/// upload leaves it; the clip's id.
pub(crate) fn with_copy(rig: &Rig, video: &Path, now: &dyn Clock) -> ClipId {
    with_copy_of(rig, video, now, |_copy| {})
}

/// [`with_copy`] with what `is` says of the copy.
fn with_copy_of(
    rig: &Rig,
    video: &Path,
    now: &dyn Clock,
    is: impl FnOnce(&mut CloudCopy),
) -> ClipId {
    let mut sidecar = Rig::sidecar(video);
    let mut copy = CloudCopy {
        beside: std::collections::BTreeMap::new(),
        sent: std::collections::BTreeMap::new(),
        objects: Objects::default(),
        target: rig.target.clone(),
        object: "Test Game/clip.mp4".to_owned(),
        size: ByteSize::from_bytes(4096),
        file_modified: now.wall_now(),
        etag: "\"0\"".to_owned(),
        crc64nvme: None,
        uploaded: now.wall_now(),
        verified: true,
        left: Vec::new(),
    };
    is(&mut copy);
    sidecar.copies.push(copy.into_copy("Test"));
    let json = serde_json::to_vec(&sidecar).expect("a sidecar is JSON");
    std::fs::write(video.with_extension("json"), json).expect("the test's own file");
    sidecar.id
}

/// What a menu's ask of `clips` offers for each: each action's id and why it is not offered
/// now. The add-on answers the whole ask in one message, an offer per clip in the order asked.
fn menus_of<const N: usize>(
    app: &FakeApp,
    clips: [ClipId; N],
) -> [Vec<(String, Option<String>)>; N] {
    let clips = clips.map(|clip| clip.to_string());
    let named = clips.to_vec();
    app.send(&ToStorage::ClipActions { ask: 7, clips: named, video: None });
    let offers = app.message(|message| match message {
        FromStorage::Actions { ask: 7, offers } => Some(offers),
        _ => None,
    });
    let answered: Vec<&str> = offers.iter().map(|offer| offer.clip.as_str()).collect();
    assert_eq!(answered, clips.iter().map(String::as_str).collect::<Vec<_>>(), "one message");
    let entries = |offer: ClipOffer| {
        offer.actions.into_iter().map(|action| (action.id, action.disabled)).collect()
    };
    let menus: Vec<Vec<(String, Option<String>)>> = offers.into_iter().map(entries).collect();
    menus.try_into().expect("one offer per clip")
}

/// Regression: the connection test of a target waited for the game's end. It dials at once.
#[test]
fn a_target_is_tested_during_a_game() {
    let rig = Rig::new("test-in-game");
    let target = Untouched::listen();
    rig.store_keys("test-access", "test-secret-0001");
    let cloud = rig.cloud(place(&target.endpoint, "clips", ""), None);
    let steps = steps();
    let recorder = recorder_at(&rig, in_game());
    let uploader = rig.serve(&steps, &cloud);
    let _app = FakeApp::connect(&rig, &uploader);
    target.accepted.wait_for(1);
    recorder.report();
    uploader.ends();
}

/// What the user asks of a copy passes the game gate as "Upload now" does. While the recorder
/// reports a game, the menus hold back no entry and each pick dials the target; by itself the
/// add-on dials nothing.
#[test]
fn every_action_on_a_copy_dials_during_a_game() {
    let rig = Rig::new("bring-back");
    let target = Untouched::listen();
    rig.store_keys("test-access", "test-secret-0001");
    let cloud = rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false)));
    let steps = steps();
    let now = steps.wall_now();
    let here = with_copy(&rig, &rig.clip("here", 1, 4096, 1, now), &*steps);
    let away_video = rig.clip("away", 2, 4096, 1, now);
    let away = with_copy(&rig, &away_video, &*steps);
    std::fs::remove_file(&away_video).expect("the test's own file");
    let recorder = recorder_at(&rig, in_game());
    let uploader = rig.serve(&steps, &cloud);
    let app = FakeApp::connect(&rig, &uploader);
    recorder.heard(&steps);
    app.waits_for(WaitReason::Game.text());

    // One ask for both clips, answered in one message.
    let free = |ids: [&str; 2]| ids.map(|id| (id.to_owned(), None)).to_vec();
    let wanted = [free([REMOVE_FROM_PC, DELETE_REMOTE]), free([BRING_BACK, DELETE_REMOTE])];
    assert_eq!(menus_of(&app, [here, away]), wanted);
    recorder.report();
    steps.walk(SECOND, 1, || recorder.reports());
    assert_eq!(target.connections(), 0, "nothing dialled by itself");

    app.invoke(DELETE_REMOTE, Some(here));
    target.accepted.wait_for(1);
    app.invoke(BRING_BACK, Some(away));
    target.accepted.wait_for(2);
    recorder.report();
    uploader.ends();
}

/// Regression: a key that may not list its bucket is told that the track may not be read which the clip
/// never had, and the clip did not come back at all. It comes without one, and its copy goes. Where a track
/// went up with the clip it stays there with the whole copy: it would go with that.
#[test]
fn a_clip_without_a_track_comes_back_with_a_key_that_may_not_list() {
    for has_track in [false, true] {
        let rig = Rig::new("no-list");
        rig.store_keys("test-access", "test-secret-0001");
        let (steps, store) = (steps(), Store::start(Ways::Md5));
        let video = rig.clip("away", 1, 4096, 1, steps.wall_now());
        let bytes = std::fs::read(&video).unwrap();
        let object = "clips/Test Game/away (x0123456789abcdef).mp4".to_owned();
        let etag = store.put(&object, bytes.clone());
        let clip = with_copy_of(&rig, &video, &*steps, |own| {
            (own.object, own.etag) = (object.clone(), etag);
            if has_track {
                let track = own.sibling(INPUT).unwrap();
                let track = Recorded { object: track, ..Recorded::default() };
                own.objects.beside.insert(INPUT.to_owned(), track);
            }
        });
        let json = std::fs::read(video.with_extension("json")).unwrap();
        store.put(&object.replace("mp4", "json"), json);
        std::fs::remove_file(&video).unwrap();
        let there = store.clone();
        store.meets(move |asked| {
            let is_told = asked.method == "DELETE" || there.object(&asked.object).is_some();
            if is_told {
                Act::Serve
            } else {
                Act::Answer(Reply::error("403 Forbidden", "AccessDenied"))
            }
        });

        let recorder = recorder_at(&rig, in_game());
        let cloud = rig.cloud(place(&store.endpoint(), "bucket", "clips"), Some(checked(false)));
        let serving = rig.serve(&steps, &cloud);
        let app = FakeApp::connect(&rig, &serving);
        recorder.heard(&steps);
        app.invoke(BRING_BACK, Some(clip));
        let came = app.message(|message| match message {
            FromStorage::Done { outcome, .. } => Some(Ok(outcome)),
            FromStorage::Failed { sentence, .. } => Some(Err(sentence)),
            _ => None,
        });
        if has_track {
            assert!(came.is_err() && !video.exists() && store.object(&object).is_some());
            continue;
        }
        assert_eq!(came, Ok(Outcome::Changed));
        assert_eq!(std::fs::read(&video).unwrap(), bytes);
        assert!(store.object(&object).is_none());
        assert!(store.object(&object.replace("mp4", "json")).is_none());
    }
}

/// While the uploads are paused the uploader still finds a recorder that came later: the user's
/// action on a copy dials, and is not refused for a game that does not run.
#[test]
fn a_paused_uploader_finds_the_recorder_that_came_later() {
    let rig = Rig::new("paused-reconnect");
    let target = Untouched::listen();
    rig.store_keys("test-access", "test-secret-0001");
    let cloud = rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false)));
    let steps = steps();
    let now = steps.wall_now();
    // `Rig::clip` stamps its video a day before `now`: the copy is of the video as it is.
    let written = WallTime::from_unix_millis(now.as_unix_millis() - 86_400_000);
    let video = rig.clip("here", 1, 4096, 1, now);
    let clip = with_copy_of(&rig, &video, &*steps, |own| own.file_modified = written);
    let uploader = rig.serve(&steps, &cloud);
    let app = FakeApp::connect(&rig, &uploader);
    app.send(&ToStorage::Pause);
    app.status(|status| status.activity == Activity::Paused);
    steps.wait_rest(0);
    let sleeps = steps.sleeps();
    assert!(sleeps.is_some_and(|span| span <= RECONNECT), "it looks again by itself: {sleeps:?}");
    let recorder = recorder_at(&rig, RecorderState::WaitingForGame);
    steps.advance(RECONNECT);
    recorder.heard(&steps);
    app.invoke(CHECK_COPY, Some(clip));
    target.accepted.wait_for(1);
    uploader.ends();
}

/// The user's pick on a multi-selection arrives once per selected clip, also for the
/// clips it does not fit, and those end done with nothing to say: "Upload now" on a clip that
/// is up as its video is now and on one whose video is not here (their slots go out again
/// without them, so the app's own "queued" ends), and Bring back on a clip whose video is here.
/// Of six Bring backs with a download to make, four start and the other two wait: one stopped
/// while it waits ends at once with the sentence of a stopped download, and when a running one
/// ends, the one that waited longest starts.
#[test]
fn a_selections_jobs_end_without_a_word_where_they_do_not_fit_and_four_bring_backs_run_at_once() {
    let rig = Rig::new("selection");
    let target = Silent::listen();
    rig.store_keys("test-access", "test-secret-0001");
    let cloud = rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false)));
    let steps = steps();
    let now = steps.wall_now();
    // `Rig::clip` stamps its video a day before `now`: the copy is of the video as it is.
    let written = WallTime::from_unix_millis(now.as_unix_millis() - 86_400_000);
    let video = rig.clip("up", 1, 4096, 1, now);
    let up = with_copy_of(&rig, &video, &*steps, |own| own.file_modified = written);
    let away: Vec<ClipId> = (2..=7)
        .map(|id| {
            let video = rig.clip(&format!("away {id}"), id, 4096, 1, now);
            let clip = with_copy(&rig, &video, &*steps);
            std::fs::remove_file(&video).expect("the test's own file");
            clip
        })
        .collect();
    let recorder = recorder_at(&rig, in_game());
    let uploader = rig.serve(&steps, &cloud);
    let app = FakeApp::connect(&rig, &uploader);
    recorder.heard(&steps);
    app.waits_for(WaitReason::Game.text());
    let slots = || {
        app.message(|message| match message {
            FromStorage::Slots(slots) => Some(slots),
            _ => None,
        })
    };
    let done = |job: u64| {
        app.message(|message| match message {
            FromStorage::Done { job: ended, outcome, sentence, .. } if ended == job => {
                Some((outcome, sentence))
            }
            _ => None,
        })
    };
    app.send(&ToStorage::Watch { on: true });
    assert_eq!(slots(), [], "a new watcher's slots: nothing on them");

    for (clip, what) in [(up, "up already"), (away[0], "its video is not here")] {
        let job = app.invoke(UPLOAD_NOW, Some(clip));
        assert_eq!(done(job), (Outcome::Nothing, None), "an upload of a clip that is {what}");
        assert_eq!(slots(), [], "the slots again, without the clip that is {what}");
    }
    let job = app.invoke(BRING_BACK, Some(up));
    assert_eq!(done(job), (Outcome::Nothing, None), "a Bring back of a clip that is here");

    // Six Bring backs: four start. The places are taken on the pipe's thread in the order the
    // jobs came, and the stop of the last one is answered after the six were taken, so a fifth
    // start, which only a freed place could bring, would be counted here.
    let jobs: Vec<u64> = away.iter().map(|clip| app.invoke(BRING_BACK, Some(*clip))).collect();
    let started = std::cell::Cell::new(0);
    let starts = |until: &dyn Fn(&FromStorage) -> bool| {
        app.message(|message| {
            if let FromStorage::Started { .. } = message {
                started.set(started.get() + 1);
            }
            until(&message).then_some(message)
        })
    };
    starts(&|_| started.get() == 4);
    let last = jobs[5];
    app.send(&ToStorage::Cancel { job: last });
    let stopped =
        starts(&|message| matches!(message, FromStorage::Failed { job, .. } if *job == last));
    let said = "The download was stopped; nothing changed on this PC.".to_owned();
    assert_eq!(stopped, FromStorage::Failed { job: last, sentence: said });
    assert_eq!(started.get(), 4, "four of six download at once, the others wait");

    // The running ones are answered and end; the job that waited takes a place.
    target.speak();
    let next = starts(&|message| matches!(message, FromStorage::Started { .. }));
    assert_eq!(next, FromStorage::Started { job: jobs[4] }, "the one that waited longest");
    recorder.report();
    uploader.ends();
}

/// Takes a status that waits for `reason` (`None`: for nothing it names).
fn waits(reason: Option<&str>) -> impl Fn(FromStorage) -> Option<()> + '_ {
    move |message| match message {
        FromStorage::Status(status) if status.waits_for.as_deref() == reason => Some(()),
        _ => None,
    }
}

/// Regression: a key that may not list the unfinished uploads of its bucket sent no clip at all. What they
/// leave there holds up nobody, and the user does not hear of it.
#[test]
fn a_key_that_may_not_list_unfinished_uploads_still_sends_clips() {
    let rig = Rig::new("no-sweep");
    let store = Store::start(Ways::Md5);
    store.meets(|asked| {
        if asked.method == "GET" && asked.query.contains_key("uploads") {
            return Act::Answer(Reply::error("403 Forbidden", "AccessDenied"));
        }
        Act::Serve
    });
    rig.store_keys("test-access", "test-secret-0001");
    let steps = steps();
    rig.clip("old", 1, 4096, 40, steps.wall_now());
    let recorder = recorder_at(&rig, RecorderState::WaitingForGame);
    let uploader = rig.serve(&steps, &quiet(&rig, place(&store.endpoint(), "bucket", "clips")));
    let app = FakeApp::connect(&rig, &uploader);
    recorder.heard(&steps);
    open_the_gates(&steps, &recorder);
    let went = app.message(|message| match message {
        FromStorage::ClipChanged { .. } => Some(Ok(())),
        FromStorage::Status(status) if status.activity == Activity::Stopped => {
            Some(Err(status.last_problem))
        }
        _ => None,
    });
    assert_eq!(went, Ok(()));
    app.send(&ToStorage::QueryStatus);
    let status = app.status(|status| status.in_flight.is_none() && status.waiting == 0);
    assert_eq!(status.last_problem, None);
    let is_sweep = |asked: &Asked| asked.query.contains_key("uploads");
    assert_eq!(store.asked().iter().filter(|asked| is_sweep(asked)).count(), 1);
}

/// Clips go up side by side. Ten clips are due by their age and the target takes every
/// upload without ever answering it, so each one stays in flight. The sweep of unfinished
/// uploads goes first, and the clips wait for it however long it talks to the target; then
/// eight go at once and no more, each with a slot of its own. The clip the user then asks for starts beside the full
/// row. A game closes the connections of every automatic upload within 5 s, and the
/// user's goes on.
#[test]
fn clips_go_up_side_by_side_and_a_game_stops_all_but_the_owners() {
    let rig = Rig::new("side-by-side");
    let target = Holding::listen();
    rig.store_keys("test-access", "test-secret-0001");
    let steps = steps();
    let now = steps.wall_now();
    let cloud = quiet(&rig, place(&target.endpoint, "clips", ""));
    for id in 1..=10 {
        rig.clip(&format!("old {id}"), id, 4096, 40 + i64::try_from(id).unwrap(), now);
    }
    let young = Rig::sidecar(&rig.clip("young", 99, 4096, 1, now)).id;
    let recorder = recorder_at(&rig, RecorderState::WaitingForGame);
    let uploader = rig.serve(&steps, &cloud);
    let app = FakeApp::connect(&rig, &uploader);
    recorder.heard(&steps);
    app.send(&ToStorage::Watch { on: true });

    // The minute without a game, the line's measurement and its 30 quiet seconds. Then the sweep of
    // unfinished uploads goes first and alone, with no reason to show.
    open_the_gates(&steps, &recorder);
    app.message(waits(Some(WaitReason::LineMeasuring.text())));
    app.message(waits(None));
    target.listed().wait_for(1);
    // The sweep talks to the target in real time: while it waits, the clock goes on and no clip
    // starts.
    walk(&steps, &recorder, 2);
    assert_eq!(target.taken().get(), 0, "the clips wait for the sweep");

    // The sweep's answer starts the clips in the round it arrives in, the clock standing still.
    target.answer_listings();
    let going =
        |slots: &[ClipSlot]| slots.iter().filter(|slot| slot.phase == Some(Phase::Going)).count();
    app.message(|message| match message {
        FromStorage::Slots(slots) if going(&slots) == 8 => Some(()),
        _ => None,
    });
    target.taken().wait_for(8);
    steps.walk(SECOND, 2, || recorder.reports());
    assert_eq!(target.held(), 8, "ten clips are due, and eight go at once");

    app.invoke(UPLOAD_NOW, Some(young));
    slot_of(&app, young, |slot| slot.phase == Some(Phase::Going));
    target.taken().wait_for(9);

    // The 5 s are clock time: the uploads close in the round after the report, with the
    // clock standing still.
    let before = target.dropped().get();
    recorder.says(&in_game());
    target.dropped().wait_for(before + 8);
    for _second in 0..2 {
        steps.advance(SECOND);
        recorder.report();
        steps.wait_rest(recorder.reports());
    }
    assert_eq!(target.held(), 1, "the user's upload goes on, and no automatic one came back");
    uploader.ends();
}
