//! The uploader as a process, without a target that answers: one instance, the start and the end
//! with the module's switch, the wait reasons on the app's pipe, that the add-on by itself dials
//! nothing before the recorder has said that no game runs, and that an upload and a Bring back the
//! user started by hand dial during a game. The target here is a loopback listener that counts what
//! it is offered; for the uploads side by side one that takes every upload and never answers it
//! (`support/holding.rs`) and answers the sweep when the test lets it; for a selection's Bring
//! backs one that answers nothing until the test lets it (`support/silent.rs`).
//!
//! The uploader runs on a clock the test steps (`support`, module doc): its own intervals are
//! part of what the tests check, and they pass in the moment the test steps over them. Before
//! a test says that nothing was dialled it waits for the uploader's rest after the recorder's
//! reports. The tests need a connection Windows calls internet access, as the uploader does.

#[path = "support/holding.rs"]
mod holding;
#[path = "support/silent.rs"]
mod silent;
mod support;

use std::path::Path;
use std::time::Duration;

use addon_cloud_s3::Ended;
use bsp_addon::message::action::{
    BRING_BACK, CHECK_COPY, DELETE_REMOTE, REMOVE_FROM_PC, UPLOAD_NOW,
};
use bsp_addon::message::slot::{ClipSlot, Phase};
use bsp_addon::message::status::Activity;
use bsp_addon::message::{FromAddon, Outcome, ToAddon};
use bsp_addon_kit::recorder::RECONNECT;
use bsp_cloud::gate::WaitReason;
use bsp_cloud::settings::{LineMeasurement, TimeWindow, Weekdays};
use bsp_cloud::{CloudCopy, CloudSettings};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::Settings;
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock, QpcClock, TimeSpan, WallTime, utc_offset_minutes};
use bsp_model::units::{Bitrate, ByteSize};
use bsp_store::settings_file;
use bsp_testkit::Watchdog;

use holding::Holding;
use silent::Silent;
use support::{
    FakeApp, FakeRecorder, Rig, Stopwatch, Untouched, checked, place, steps, walk, walk_until,
};

/// The hang guard of every wait on an event.
const SOON: TimeSpan = TimeSpan::from_secs(10);
const SECOND: TimeSpan = TimeSpan::from_secs(1);

fn in_game() -> RecorderState {
    RecorderState::Buffering { game: GameId::new("test") }
}

#[test]
fn the_uploader_ends_itself_while_the_add_on_is_off_or_has_no_target() {
    let _watchdog = Watchdog::new("module off", Duration::from_mins(1));
    let rig = Rig::new("off");
    assert_eq!(rig.serve(&steps()).ended(SOON), Ended::Stopped, "no settings file: off");
    rig.save(&CloudSettings::default());
    let steps = steps();
    let addon = rig.serve(&steps);
    // It gives an app that started it the first reconnect interval to connect.
    steps.wait_rest(0);
    steps.advance(RECONNECT);
    assert_eq!(addon.ended(SOON), Ended::Stopped, "on, but nowhere to send");
}

/// The app starts the add-on to set up its first target: without one it stays while an app
/// is connected, and ends after the app went.
#[test]
fn without_a_target_the_add_on_stays_while_an_app_is_connected() {
    let _watchdog = Watchdog::new("no target", Duration::from_mins(1));
    let rig = Rig::new("staying");
    rig.save(&CloudSettings::default());
    let steps = steps();
    let addon = rig.serve(&steps);
    let app = FakeApp::connect(&rig.addon_pipe, &steps);
    app.waits_for(SOON, WaitReason::NoTarget.text());
    steps.walk(SECOND, 7, || 0);
    assert!(addon.runs(), "an app is connected: it stays past its first seconds");
    drop(app);
    // The pipe sees the app go on a thread of its own: the uploader looks again a reconnect
    // interval later, so the clock goes on by them until it has seen it.
    while !steps.has_ended() {
        steps.advance(RECONNECT);
        steps.wait_rest(0);
    }
    assert_eq!(addon.ended(SOON), Ended::Stopped, "the app went: it ends");
}

#[test]
fn a_second_uploader_steps_aside_and_the_first_ends_on_shutdown() {
    let _watchdog = Watchdog::new("single instance", Duration::from_mins(1));
    let rig = Rig::new("instance");
    let target = Untouched::listen();
    rig.save(&rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false))));
    let steps = steps();
    let first = rig.serve(&steps);
    let app = FakeApp::connect(&rig.addon_pipe, &steps);
    let status = app.waits_for(SOON, WaitReason::KeysMissing.text());
    assert_eq!(status.activity, Activity::Waiting, "it stays and says what is missing");
    assert_eq!(
        addon_cloud_s3::serve(rig.stepped_setup(&support::steps())).unwrap(),
        Ended::OtherInstance,
        "the recorder and the app both start it; one of the two steps aside"
    );
    rig.store_keys("test-access", "test-secret-0001");
    app.invoke("reload_settings", None);
    app.waits_for(SOON, WaitReason::NoRecorder.text());
    app.send(&ToAddon::Shutdown);
    assert_eq!(first.ended(SOON), Ended::Stopped);
    assert_eq!(target.connections(), 0);
}

#[test]
fn nothing_is_dialled_without_the_recorders_word_and_the_app_reads_why() {
    let _watchdog = Watchdog::new("wait reasons", Duration::from_mins(2));
    let rig = Rig::new("reasons");
    let target = Untouched::listen();
    rig.store_keys("test-access", "test-secret-0001");
    rig.save(&rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false))));
    let steps = steps();
    let now = steps.wall_now();
    rig.clip("old", 1, 4096, 40, now);
    rig.clip("young", 2, 4096, 1, now);
    let uploader = rig.serve(&steps);
    let app = FakeApp::connect(&rig.addon_pipe, &steps);

    // No recorder: nothing is read, nothing is dialled.
    let status = app.waits_for(SOON, WaitReason::NoRecorder.text());
    assert_eq!((status.activity, status.in_flight), (Activity::Waiting, None));
    steps.walk(SECOND, 2, || 0);
    assert_eq!(target.connections(), 0, "no recorder means no connection at all");

    // A recorder with a game: found at the next reconnect, and still nothing.
    let recorder = FakeRecorder::start(&rig.recorder_pipe, in_game());
    steps.advance(RECONNECT);
    app.waits_for(SOON, WaitReason::Game.text());
    let asked = recorder.queries();
    for _second in 0..3 {
        steps.advance(SECOND);
        recorder.report();
        steps.wait_rest(recorder.reports());
    }
    assert_eq!(recorder.queries(), asked, "during a game the uploader asks the recorder nothing");

    // The game ends: the library is read, the minute without a game begins.
    recorder.set(RecorderState::WaitingForGame);
    let status = app.status(SOON, |status| {
        status.waits_for.as_deref() == Some(WaitReason::AfterGame.text()) && status.waiting == 1
    });
    assert_eq!(status.activity, Activity::Waiting, "the one clip older than a month waits");

    // A pause and a resume act in the round right after their message: the clock stands
    // still meanwhile, so no tick of the uploader's could have brought the change. The real
    // time it took is printed; it is the machine's as much as the code's.
    let paused = Stopwatch::start();
    app.send(&ToAddon::Pause);
    let status = app.status(SOON, |status| status.activity == Activity::Paused);
    assert_eq!(status.waits_for.as_deref(), Some(WaitReason::Paused.text()));
    println!("pause: {}", paused.elapsed());
    let resumed = Stopwatch::start();
    app.send(&ToAddon::Resume);
    app.status(SOON, |status| status.activity == Activity::Waiting);
    println!("resume: {}", resumed.elapsed());

    // A game starts again: the reason follows the recorder's report at once.
    let started = Stopwatch::start();
    recorder.set(in_game());
    app.waits_for(SOON, WaitReason::Game.text());
    println!("the report: {}", started.elapsed());

    // "Measure again" during the game: the measurement waits for the game gate as a clip does.
    app.invoke("measure_line", None);
    app.send(&ToAddon::QueryStatus);
    let asked = app.status(SOON, |status| status.waits_for.is_some());
    assert_eq!(asked.waits_for.as_deref(), Some(WaitReason::Game.text()));
    assert_eq!(rig.measured(), None, "{asked:?}");

    // The add-on is switched off: the uploader ends itself in the round after the reload, the
    // clock standing still. Its own settings stay; the base's switch goes off.
    settings_file::save(&rig.paths, &Settings::default()).unwrap();
    let switched_off = Stopwatch::start();
    app.invoke("reload_settings", None);
    assert_eq!(uploader.ended(SOON), Ended::Stopped);
    println!("the reload: {}", switched_off.elapsed());
    assert_eq!(target.connections(), 0, "never a minute without a game: never dialled");
}

/// The slot of `clip` in the next slots `wanted` holds for; fails the test after `within`.
fn slot_of(app: &FakeApp, clip: ClipId, within: TimeSpan, wanted: impl Fn(&ClipSlot) -> bool) {
    let clip = clip.to_string();
    app.message(within, |message| match message {
        FromAddon::Slots(slots) => slots.into_iter().find(|slot| slot.clip == clip && wanted(slot)),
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
    let _watchdog = Watchdog::new("by hand", Duration::from_mins(2));
    let rig = Rig::new("by-hand");
    let target = Untouched::listen();
    rig.store_keys("test-access", "test-secret-0001");
    let steps = steps();
    let now = steps.wall_now();
    // One window, ten hours from now: the hours are closed for the whole test.
    let local = now.with_offset_minutes(utc_offset_minutes()).as_unix_millis();
    let minute = u16::try_from(local.rem_euclid(86_400_000) / 60_000).unwrap();
    let (start, end) = ((minute + 600) % 1440, (minute + 601) % 1440);
    let mut cloud = rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false)));
    cloud.network.hours = vec![TimeWindow { days: Weekdays::ALL, start, end }];
    // The lowest threshold there is (20 % of the slowest line), and a measurement that is not
    // wanted again.
    cloud.network.line = Some(Bitrate::from_mbps(1));
    cloud.network.quiet_line = Bitrate::from_kbps(200);
    cloud.network.measured = Some(LineMeasurement {
        at: now,
        interface: 0,
        upload: Bitrate::from_mbps(100),
        download: Some(Bitrate::from_mbps(100)),
    });
    rig.save(&cloud);
    rig.clip("old", 2, 4096, 40, now);
    let young = Rig::sidecar(&rig.clip("young", 1, 4096, 1, now)).id;
    let recorder = FakeRecorder::start(&rig.recorder_pipe, in_game());
    let uploader = rig.serve(&steps);
    let app = FakeApp::connect(&rig.addon_pipe, &steps);
    recorder.heard(&steps);
    app.send(&ToAddon::Watch { on: true });

    // By itself the add-on waits: the hours come before the recorder is asked.
    app.waits_for(SOON, WaitReason::OutsideHours.text());
    steps.walk(SECOND, 1, || recorder.reports());
    assert_eq!(target.connections(), 0, "nothing dialled by itself");

    // The user's clip starts during the game, outside the hours and without looking at the
    // line, and the target is dialled.
    app.invoke(UPLOAD_NOW, Some(young));
    slot_of(&app, young, SOON, |slot| slot.phase == Some(Phase::Going));
    target.accepted.wait_for(1, SOON, "the user's upload dials");
    recorder.report();
    app.send(&ToAddon::Shutdown);
    assert_eq!(uploader.ended(SOON), Ended::Stopped);
}

/// Records a verified copy on the rig's target in the sidecar of the clip at `video`, as an
/// upload leaves it; the clip's id.
fn with_copy(rig: &Rig, video: &Path, now: &dyn Clock) -> ClipId {
    with_copy_of(rig, video, now, now.wall_now())
}

/// [`with_copy`] of the video as it was written at `file_modified`.
fn with_copy_of(rig: &Rig, video: &Path, now: &dyn Clock, file_modified: WallTime) -> ClipId {
    let mut sidecar = Rig::sidecar(video);
    let copy = CloudCopy {
        beside: std::collections::BTreeMap::new(),
        target: rig.target.clone(),
        object: "Test Game/clip.mp4".to_owned(),
        size: ByteSize::from_bytes(4096),
        file_modified,
        etag: "\"0\"".to_owned(),
        crc64nvme: None,
        uploaded: now.wall_now(),
        verified: true,
    };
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
    app.send(&ToAddon::ClipActions { ask: 7, clips: clips.to_vec() });
    let offers = app.message(SOON, |message| match message {
        FromAddon::Actions { ask: 7, offers } => Some(offers),
        _ => None,
    });
    let answered: Vec<&str> = offers.iter().map(|offer| offer.clip.as_str()).collect();
    assert_eq!(answered, clips.iter().map(String::as_str).collect::<Vec<_>>(), "one message");
    let entries = |offer: bsp_addon::message::ClipOffer| {
        offer.actions.into_iter().map(|action| (action.id, action.disabled)).collect()
    };
    let menus: Vec<Vec<(String, Option<String>)>> = offers.into_iter().map(entries).collect();
    menus.try_into().expect("one offer per clip")
}

/// "Bring back to this PC" is the user's own ask of the moment, as "Upload now" is, and passes the
/// game gate as it does. While the recorder reports a game, the menu of a clip only on its copy
/// offers Bring back with no word of the game and its job dials the target; "Remove from this PC"
/// and "Delete in the cloud storage" name the game, are refused and dial nothing, and by itself the
/// add-on dials nothing.
#[test]
fn a_bring_back_by_hand_dials_during_a_game_and_the_other_copy_actions_wait() {
    const NOT_IN_GAME: &str = "Not while a game runs: do this once the game has ended.";
    let _watchdog = Watchdog::new("bring back", Duration::from_mins(2));
    let rig = Rig::new("bring-back");
    let target = Untouched::listen();
    rig.store_keys("test-access", "test-secret-0001");
    rig.save(&rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false))));
    let steps = steps();
    let now = steps.wall_now();
    let here = with_copy(&rig, &rig.clip("here", 1, 4096, 1, now), &*steps);
    let away_video = rig.clip("away", 2, 4096, 1, now);
    let away = with_copy(&rig, &away_video, &*steps);
    std::fs::remove_file(&away_video).expect("the test's own file");
    let recorder = FakeRecorder::start(&rig.recorder_pipe, in_game());
    let uploader = rig.serve(&steps);
    let app = FakeApp::connect(&rig.addon_pipe, &steps);
    recorder.heard(&steps);
    app.waits_for(SOON, WaitReason::Game.text());

    // The entries that wait say so, and their jobs are refused before anything is dialled.
    let game = || Some(NOT_IN_GAME.to_owned());
    let waiting = [(REMOVE_FROM_PC.to_owned(), game()), (DELETE_REMOTE.to_owned(), game())];
    // One ask for both clips, answered in one message.
    let offered = [(BRING_BACK.to_owned(), None), (DELETE_REMOTE.to_owned(), game())];
    assert_eq!(menus_of(&app, [here, away]), [waiting.to_vec(), offered.to_vec()]);
    for action in [REMOVE_FROM_PC, DELETE_REMOTE] {
        app.invoke(action, Some(here));
        let refused = app.message(SOON, |message| match message {
            FromAddon::Failed { sentence, .. } => Some(sentence),
            _ => None,
        });
        assert_eq!(refused, NOT_IN_GAME, "{action}");
    }
    recorder.report();
    steps.walk(SECOND, 1, || recorder.reports());
    assert_eq!(target.connections(), 0, "nothing dialled by the actions that wait");

    // Bring back: offered without the game's word, and its job dials during the game.
    let [away_menu] = menus_of(&app, [away]);
    assert_eq!(away_menu, offered, "the video is only on its copy");
    app.invoke(BRING_BACK, Some(away));
    target.accepted.wait_for(1, SOON, "the user's Bring back dials");
    recorder.report();
    app.send(&ToAddon::Shutdown);
    assert_eq!(uploader.ended(SOON), Ended::Stopped);
}

/// While the uploads are paused the uploader still finds a recorder that came later: the user's
/// action on a copy dials, and is not refused for a game that does not run.
#[test]
fn a_paused_uploader_finds_the_recorder_that_came_later() {
    let _watchdog = Watchdog::new("paused reconnect", Duration::from_mins(1));
    let rig = Rig::new("paused-reconnect");
    let target = Untouched::listen();
    rig.store_keys("test-access", "test-secret-0001");
    rig.save(&rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false))));
    let steps = steps();
    let now = steps.wall_now();
    // `Rig::clip` stamps its video a day before `now`: the copy is of the video as it is.
    let written = WallTime::from_unix_millis(now.as_unix_millis() - 86_400_000);
    let clip = with_copy_of(&rig, &rig.clip("here", 1, 4096, 1, now), &*steps, written);
    let uploader = rig.serve(&steps);
    let app = FakeApp::connect(&rig.addon_pipe, &steps);
    app.send(&ToAddon::Pause);
    app.status(SOON, |status| status.activity == Activity::Paused);
    steps.wait_rest(0);
    let sleeps = steps.sleeps();
    assert!(sleeps.is_some_and(|span| span <= RECONNECT), "it looks again by itself: {sleeps:?}");
    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    steps.advance(RECONNECT);
    recorder.heard(&steps);
    app.invoke(CHECK_COPY, Some(clip));
    target.accepted.wait_for(1, SOON, "the check asks the target");
    app.send(&ToAddon::Shutdown);
    assert_eq!(uploader.ended(SOON), Ended::Stopped);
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
    let _watchdog = Watchdog::new("selection", Duration::from_mins(2));
    let rig = Rig::new("selection");
    let target = Silent::listen();
    rig.store_keys("test-access", "test-secret-0001");
    rig.save(&rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false))));
    let steps = steps();
    let now = steps.wall_now();
    // `Rig::clip` stamps its video a day before `now`: the copy is of the video as it is.
    let written = WallTime::from_unix_millis(now.as_unix_millis() - 86_400_000);
    let up = with_copy_of(&rig, &rig.clip("up", 1, 4096, 1, now), &*steps, written);
    let away: Vec<ClipId> = (2..=7)
        .map(|id| {
            let video = rig.clip(&format!("away {id}"), id, 4096, 1, now);
            let clip = with_copy(&rig, &video, &*steps);
            std::fs::remove_file(&video).expect("the test's own file");
            clip
        })
        .collect();
    let recorder = FakeRecorder::start(&rig.recorder_pipe, in_game());
    let uploader = rig.serve(&steps);
    let app = FakeApp::connect(&rig.addon_pipe, &steps);
    recorder.heard(&steps);
    app.waits_for(SOON, WaitReason::Game.text());
    let slots = || {
        app.message(SOON, |message| match message {
            FromAddon::Slots(slots) => Some(slots),
            _ => None,
        })
    };
    let done = |job: u64| {
        app.message(SOON, |message| match message {
            FromAddon::Done { job: ended, outcome, sentence } if ended == job => {
                Some((outcome, sentence))
            }
            _ => None,
        })
    };
    app.send(&ToAddon::Watch { on: true });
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
    let starts = |until: &dyn Fn(&FromAddon) -> bool| {
        app.message(SOON, |message| {
            if let FromAddon::Started { .. } = message {
                started.set(started.get() + 1);
            }
            until(&message).then_some(message)
        })
    };
    starts(&|_| started.get() == 4);
    let last = jobs[5];
    app.send(&ToAddon::Cancel { job: last });
    let stopped =
        starts(&|message| matches!(message, FromAddon::Failed { job, .. } if *job == last));
    let said = "The download was stopped; nothing changed on this PC.".to_owned();
    assert_eq!(stopped, FromAddon::Failed { job: last, sentence: said });
    assert_eq!(started.get(), 4, "four of six download at once, the others wait");

    // The running ones are answered and end; the job that waited takes a place.
    target.speak();
    let next = starts(&|message| matches!(message, FromAddon::Started { .. }));
    assert_eq!(next, FromAddon::Started { job: jobs[4] }, "the one that waited longest");
    recorder.report();
    app.send(&ToAddon::Shutdown);
    assert_eq!(uploader.ended(SOON), Ended::Stopped);
}

/// Takes a status that waits for `reason` (`None`: for nothing it names).
fn waits(reason: Option<&str>) -> impl Fn(FromAddon) -> Option<()> + '_ {
    move |message| match message {
        FromAddon::Status(status) if status.waits_for.as_deref() == reason => Some(()),
        _ => None,
    }
}

/// Clips go up side by side. Ten clips are due by their age and the target takes every
/// upload without ever answering it, so each one stays in flight. The sweep of unfinished
/// uploads goes first, and the clips wait for it however long it talks to the target; then
/// eight go at once and no more, each with a slot of its own. The clip the user then asks for starts beside the full
/// row. A game closes the connections of every automatic upload within 5 s, and the
/// user's goes on.
#[test]
fn clips_go_up_side_by_side_and_a_game_stops_all_but_the_owners() {
    let _watchdog = Watchdog::new("side by side", Duration::from_mins(3));
    let rig = Rig::new("side-by-side");
    let target = Holding::listen();
    rig.store_keys("test-access", "test-secret-0001");
    let steps = steps();
    let now = steps.wall_now();
    let mut cloud = rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false)));
    // A line the test's own loopback traffic never makes busy, and a measurement on the
    // interface the target is reached on, so none is wanted.
    cloud.network.line = Some(Bitrate::from_mbps(4000));
    cloud.network.quiet_line = Bitrate::from_mbps(800);
    let loopback = std::net::IpAddr::from(std::net::Ipv4Addr::LOCALHOST);
    let sample = bsp_cloud::LineCounters::to(loopback).sample(QpcClock.now());
    cloud.network.measured = Some(LineMeasurement {
        at: now,
        interface: sample.expect("Windows reads the loopback interface's counters").interface,
        upload: Bitrate::from_mbps(100),
        download: Some(Bitrate::from_mbps(100)),
    });
    rig.save(&cloud);
    for id in 1..=10 {
        rig.clip(&format!("old {id}"), id, 4096, 40 + i64::try_from(id).unwrap(), now);
    }
    let young = Rig::sidecar(&rig.clip("young", 99, 4096, 1, now)).id;
    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    let uploader = rig.serve(&steps);
    let app = FakeApp::connect(&rig.addon_pipe, &steps);
    recorder.heard(&steps);
    app.send(&ToAddon::Watch { on: true });

    // The clips' files settle (`bsp_cloud::plan::SETTLE`) and the minute without a game passes
    // a second of the clock at a time, until the line is measured.
    let line = WaitReason::LineMeasuring.text();
    let measuring = walk_until(&steps, &recorder, 900, || app.pending(waits(Some(line))));
    measuring.expect("the minute without a game passes within 900 clock s");
    // The route to the target is resolved on a thread of the uploader's own, in real time: the
    // clock stands until the uploader took the answer in, so no step passes the line by unseen.
    steps.wait_answers(1);
    // The quiet line's samples pass a second of the clock at a time. Then the sweep of
    // unfinished uploads goes first and alone, with no reason to show.
    let sweeping = walk_until(&steps, &recorder, 900, || app.pending(waits(None)));
    sweeping.expect("the line is quiet within 900 clock s");
    target.listed().wait_for(1, SOON, "the sweep asks for the unfinished uploads");
    // The sweep talks to the target in real time: while it waits, the clock goes on and no clip
    // starts.
    walk(&steps, &recorder, 2);
    assert_eq!(target.taken().get(), 0, "the clips wait for the sweep");

    // The sweep's answer starts the clips in the round it arrives in, the clock standing still.
    target.answer_listings();
    let going =
        |slots: &[ClipSlot]| slots.iter().filter(|slot| slot.phase == Some(Phase::Going)).count();
    app.message(SOON, |message| match message {
        FromAddon::Slots(slots) if going(&slots) == 8 => Some(()),
        _ => None,
    });
    target.taken().wait_for(8, SOON, "eight clips at once");
    steps.walk(SECOND, 2, || recorder.reports());
    assert_eq!(target.held(), 8, "ten clips are due, and eight go at once");

    app.invoke(UPLOAD_NOW, Some(young));
    slot_of(&app, young, SOON, |slot| slot.phase == Some(Phase::Going));
    target.taken().wait_for(9, SOON, "the user's clip goes beside the full row");

    // The 5 s are clock time: the uploads close in the round after the report, with the
    // clock standing still. The real time it took is printed.
    let before = target.dropped().get();
    recorder.set(in_game());
    let stopped = Stopwatch::start();
    target.dropped().wait_for(before + 8, SOON, "a game closes the automatic uploads");
    println!("a game closed eight automatic uploads' connections after {}", stopped.elapsed());
    for _second in 0..2 {
        steps.advance(SECOND);
        recorder.report();
        steps.wait_rest(recorder.reports());
    }
    assert_eq!(target.held(), 1, "the user's upload goes on, and no automatic one came back");
    app.send(&ToAddon::Shutdown);
    assert_eq!(uploader.ended(SOON), Ended::Stopped);
}
