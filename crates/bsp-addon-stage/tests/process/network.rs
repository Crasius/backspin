//! The uploads over the user's line: several at once, the hours, metered connections, the speed
//! limit, the speed test, and a plan that fills up under several uploads.

use bsp_cloud::gate::WaitReason;
use bsp_cloud::measure;
use bsp_cloud::settings::{TimeWindow, Weekdays};
use bsp_ipc::storage::message::FromStorage;
use bsp_ipc::storage::message::action::{STOP_UPLOAD, UPLOAD_NOW};
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock as _, utc_offset_minutes};
use bsp_model::units::Bitrate;

use super::page::{Model, Room, Stand, State};
use super::rig::{Ask, Rig, clip_id, in_game};
use super::service::Holds;
use super::uploads::ready;

const GB: u64 = 1_000_000_000;
const MIB: u64 = 1 << 20;

fn flies(page: &Model, clip: u128) -> bool {
    let id = clip_id(clip).to_string();
    page.overview.going.contains(&id)
}

fn waits_for(page: &Model, reason: WaitReason) -> bool {
    page.overview.state == State::Held(reason.text().to_owned())
}

/// Ten clips are due and eight go at once; the one the user asks for starts beside them. "Stop
/// upload" ends that clip's upload alone and a game every one the add-on started by itself; the
/// user's goes on.
#[test]
fn net_eight_clips_go_at_once_and_a_game_stops_all_but_the_users() {
    let rig = Rig::signed_in(GB);
    for clip in 1..=10 {
        rig.clip(clip, 100_000);
    }
    rig.service.set(|state| state.stalls_from = Some(1));
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    rig.service.until("eight parts are on their way", |state| state.stalling == 8);
    running.pass(3);
    let page = running.until(|page| page.overview.going.len() == 8);
    assert_eq!(rig.service.now().stalling, 8, "ten are due, eight go");
    assert_eq!(page.overview.queued, Some(2));
    let run = page.overview.run.expect("clips go");
    assert!(run.total >= 1_000_000, "the two that wait count too: {run:?}");

    let waiting = (1..=10).find(|clip| !flies(&page, *clip)).expect("two wait");
    running.invoke(UPLOAD_NOW, waiting);
    rig.service.until("the user's goes beside them", |state| state.stalling == 9);

    let stopped = (1..=10).find(|clip| flies(&page, *clip)).expect("eight fly");
    running.invoke(STOP_UPLOAD, stopped);
    running.until(|page| !flies(page, stopped));
    rig.service.until("one connection closed", |state| state.stalling == 8);
    assert_eq!(rig.service.now().stalled, 9, "the others were not cut");

    running.recorder_says(&in_game());
    rig.service.until("the user's upload is left", |state| state.stalling == 1);
    running.pass(5);
    let page = running.until(|page| page.overview.going.len() == 1);
    assert!(flies(&page, waiting), "the user's goes on: {:?}", page.overview.going);
    assert_eq!(rig.service.now().stalling, 1, "and no other came back");
    running.stop();
}

/// Outside the upload hours nothing goes up by itself and what the user asks for does; once the
/// hours are gone the rest follows.
#[test]
fn net_the_upload_hours_hold_only_the_automatic_uploads() {
    let rig = Rig::signed_in(GB);
    let local = rig.clock().wall_now().with_offset_minutes(utc_offset_minutes()).as_unix_millis();
    let minute = u16::try_from(local.div_euclid(60_000).rem_euclid(1440)).expect("of a day");
    let at = |ahead: u16| (minute + ahead) % 1440;
    let later = TimeWindow { days: Weekdays::ALL, start: at(120), end: at(180) };
    rig.rules(|rules| rules.network.hours = vec![later]);
    let (_first, _second) = (rig.clip(1, 100_000), rig.clip(2, 100_000));
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(60);
    running.until(|page| waits_for(page, WaitReason::OutsideHours));
    assert_eq!(rig.service.calls("/store/"), 0);

    running.invoke(UPLOAD_NOW, 1);
    running.changed(1);
    assert_eq!(rig.service.now().objects.len(), 3, "the asked clip alone");

    running.ask(&Ask::Presses("Remove these hours"));
    running.pass(35);
    running.changed(2);
    running.stop();
}

/// On a metered connection no clip goes, the user's own neither, until the user allows it.
#[test]
fn net_a_metered_connection_holds_every_upload_until_it_is_allowed() {
    let mut rig = Rig::signed_in(GB);
    rig.is_metered = true;
    let (_first, _second) = (rig.clip(1, 100_000), rig.clip(2, 100_000));
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.invoke(UPLOAD_NOW, 1);
    running.pass(60);
    running.until(|page| waits_for(page, WaitReason::Metered));
    assert_eq!(rig.service.calls("/store/"), 0);

    running.ask(&Ask::Sets("Upload on metered connections", true));
    running.pass(35);
    running.all_changed([1, 2]);
    running.stop();
}

/// The speed limit holds for every upload, the user's own too: at 1 Mbit/s a clip of 3 MB needs
/// 24 s of the clock. Without the limit it goes on at the speed of the line.
#[test]
fn net_the_speed_limit_holds_an_upload_by_hand() {
    let rig = Rig::by_hand(GB);
    rig.rules(|rules| {
        rules.network.rate_limit = Some(Bitrate::from_mbps(1));
        rules.network.by_hand.rate_limit = true;
    });
    let video = rig.clip(1, 3_000_000);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.invoke(UPLOAD_NOW, 1);
    rig.service.until("the part is on its way", |state| {
        state.calls.iter().any(|call| call.starts_with("PUT /store/part/"))
    });
    running.pass(10);
    assert!(Rig::copy(&video).is_none() && rig.service.now().objects.is_empty());
    running.ask(&Ask::Sets("Limit upload speed", false));
    running.changed(1);
    assert!(Rig::copy(&video).is_some_and(|copy| copy.verified));
    running.stop();
}

/// A plan that fills up under several uploads: those that have their space end, the refused ones
/// wait without asking again and again, and once there is room every clip goes up.
#[test]
fn net_a_plan_that_fills_up_loses_no_upload() {
    let rig = Rig::signed_in(5_000_000);
    let videos = [1, 2, 3, 4].map(|clip| rig.clip(clip, 2_000_000));
    rig.service.set(|state| state.holds = Holds::Parts);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    let full = |page: &Model| matches!(page.stand, Stand::Running { room: Room::Full, .. });
    rig.service.until("two have their space", |state| state.held == 2);
    // The page is drawn once a second at most, and the clock stands still: a second passes once both
    // refusals have arrived.
    running.message("two were refused", |message| match message {
        FromStorage::Status(status) => {
            let is_full = status.space.as_ref().is_some_and(|space| space.full);
            (is_full && status.waiting == 2).then_some(())
        }
        _ => None,
    });
    running.pass(1);
    let page = running.until(|page| full(page) && page.overview.going.len() == 2);
    assert_eq!(page.overview.queued, Some(2), "the refused ones wait");

    rig.service.set(|state| state.holds = Holds::Nothing);
    let up = |videos: &[std::path::PathBuf]| {
        videos.iter().filter(|video| Rig::copy(video).is_some_and(|copy| copy.verified)).count()
    };
    running.until(|page| page.overview.going.is_empty());
    assert_eq!(up(&videos), 2, "the ones on their way went to their end");
    let asked = rig.service.calls("POST /api/v1/storage/uploads");
    running.pass(60);
    assert_eq!(rig.service.calls("POST /api/v1/storage/uploads"), asked);

    rig.service.set(|state| state.limit = GB);
    running.ask(&Ask::Opened);
    running.pass(1);
    running.until(|page| !full(page));
    running.pass(35);
    running.until(|_page| up(&videos) == 4);
    running.stop();
}

/// The speed test runs before the first upload, needs one part a connection of the user's space,
/// leaves nothing in the cloud, and its result is kept. One a game stops gives its space back at
/// once.
#[test]
fn net_the_speed_test_leaves_nothing_in_the_cloud() {
    let rig = Rig::signed_in(GB);
    rig.rules(|rules| rules.network.measured = None);
    let _video = rig.clip(1, 100_000);
    rig.service.set(|state| state.holds = Holds::Begun);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    // The test needs no quiet line. Its time starts once its upload began, and the clock stands
    // still from then on until every part is sent.
    running.open_the_gate();
    running.until(|page| matches!(page.stand, Stand::Running { .. }));
    rig.service.until("the test asks for its upload", |state| state.held == 1);
    rig.service.set(|state| (state.holds, state.held) = (Holds::Parts, 0));
    let sent = |state: &super::service::State| state.held == 16;
    rig.service.until("every connection sent a part", sent);
    let held = |state: &super::service::State| {
        state.uploads.values().map(|upload| (upload.name.clone(), upload.size)).collect::<Vec<_>>()
    };
    assert_eq!(held(&rig.service.now()), [(measure::OBJECT.to_owned(), 128 * MIB)]);
    // The 8 s of the test pass while the store keeps its answers.
    running.pass(9);
    rig.service.set(|state| state.holds = Holds::Nothing);
    let page = running.until(|page| page.speed.done == 1);
    running.quiet_the_line();
    running.changed(1);
    let found = page.speed.found.expect("the result is kept");
    let rate = i64::try_from(found.upload).expect("a rate");
    assert!((rate - 119_300_000).abs() < 1_000_000, "128 MiB in 9 s: {rate} bit/s");
    {
        let state = rig.service.now();
        assert!(state.uploads.is_empty() && state.objects.len() == 3, "the clip alone is there");
        assert_eq!(state.problems, Vec::<String>::new());
    }

    rig.service.set(|state| state.stalls_from = Some(1));
    running.ask(&Ask::Measure);
    rig.service.until("every connection sends again", |state| state.stalling == 16);
    running.recorder_says(&in_game());
    rig.service.until("the test gave its space back", |state| state.uploads.is_empty());
    // What moves by itself reaches the page once a second.
    running.pass(1);
    let page = running.until(|page| page.overview.going.is_empty());
    assert_eq!(page.speed.found, Some(found), "the old result stands");
    running.stop();
}

/// A speed test that does not fit in what is left of the plan says so and holds no clip.
#[test]
fn net_a_speed_test_without_room_holds_no_upload() {
    let rig = Rig::signed_in(50_000_000);
    rig.rules(|rules| rules.network.measured = None);
    let _video = rig.clip(1, 100_000);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    running.open_the_gate();
    let page = running.until(|page| !page.speed.failed.is_empty());
    running.quiet_the_line();
    running.changed(1);
    assert!(matches!(page.stand, Stand::Running { room: Room::Fits, .. }), "{:?}", page.stand);
    assert_eq!(page.speed.found, None);
    running.stop();
}
