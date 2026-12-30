//! The device rebuild of a session (module doc, Device loss) on a session without threads: the
//! tries follow `health::device_rebuild`, the issue names the loss and the try, a recording's
//! feed waits for the rebuild and ends when the tries are spent. The rebuild seam refuses every
//! try, so no device opens.

use std::sync::mpsc;

use bsp_capture::GameSighting;
use bsp_model::game::GameId;
use bsp_model::time::{ManualClock, TimeSpan, WallTime};
use bsp_model::units::ByteSize;

use super::*;
use crate::frame::encode::seam;
use crate::recording::Feeds;
use crate::recording::feed::feed;

fn sighting() -> GameSighting {
    GameSighting {
        game: GameId::new("cs2"),
        pid: 4_242,
        hwnd: 0x1234,
        monitor: 0x10_001,
        elevated: false,
        detected: None,
    }
}

#[test]
fn a_lost_device_is_retried_on_schedule_with_the_issue_and_given_up_with_the_recording() {
    let lost_at = Timestamp::from_hns(50_000_000);
    let manual = ManualClock::new(lost_at, WallTime::from_unix_millis(0));
    let clock = SharedClock::new(Arc::new(manual.clone()));
    let (settings, sighting) = (Settings::default(), sighting());
    let counters = Arc::new(StageCounters::default());
    let (events, _received) = mpsc::sync_channel(1);
    // Never written: the session runs without threads and its ring is the test's.
    let root = std::env::temp_dir().join(format!("bsp-engine-live-{}", std::process::id()));
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    let start = LiveStart {
        settings: &settings,
        sighting: &sighting,
        game: None,
        hud: None,
        clock: &clock,
        counters: &counters,
        devices: &crate::devices::Devices::default(),
        events: &events,
        paths: &paths,
        ssd_block: crate::ring::spill::SSD_BLOCK,
    };
    let ring = Arc::new(SharedRing::new(ByteSize::from_mib(1), TimeSpan::from_secs(30)));
    let mut live = Live::without_threads(ring, Arc::new(SessionSpecs::default()));
    seam::refuse_rebuilds(REBUILD_TRIES);
    assert_eq!(live.follow_device(start), None, "nothing is lost");
    assert_eq!(live.encoder_health().failure(), None);

    live.loss.report(DeviceRemoval::Reset);
    assert_eq!(live.follow_device(start), None, "the first try, refused");
    let issue = live.encoder_health().failure().unwrap();
    assert!(issue.contains("the GPU was reset") && issue.contains("try 1 of 10"), "{issue}");
    // A recording that starts during the rebuild keeps its video feed here.
    let (video, video_out) = feed(4_096);
    let (audio, _audio_out) = feed(4_096);
    super::feeds::start(&mut live, Feeds { video, audio: vec![(AudioTrackKind::Game, audio)] });
    assert!(live.feed.is_some() && !video_out.is_finished());

    // The later tries at 0.5, 1.5, 3.5 ... 121.5 s after the loss, none before its time.
    let due = [500, 1_500, 3_500, 7_500, 15_500, 31_500, 61_500, 91_500, 121_500];
    for (tries, after) in (2_u32..).zip(due) {
        manual.set(lost_at + TimeSpan::from_millis(after - 1));
        live.follow_device(start);
        let waited = live.encoder_health().failure().unwrap();
        assert!(waited.contains(&format!("try {} of 10", tries - 1)), "{waited}");
        manual.set(lost_at + TimeSpan::from_millis(after));
        live.follow_device(start);
        let tried = live.encoder_health().failure().unwrap();
        assert!(tried.contains(&format!("try {tries} of 10")), "{tried}");
    }
    assert!(seam::rebuild_refused().is_none(), "every refusal was taken by a try");
    assert!(live.feed.is_some(), "the recording still waits");

    manual.set(lost_at + TimeSpan::from_secs(600));
    live.follow_device(start);
    let spent = live.encoder_health().failure().unwrap();
    assert!(spent.contains("did not come back after 10 tries"), "{spent}");
    assert!(live.feed.is_none() && video_out.is_finished(), "the recording ends");
    assert_eq!(video_out.cut(), Some(Cut::DeviceLost));
    live.follow_device(start);
    assert_eq!(live.encoder_health().failure(), Some(spent), "the issue stays");
}

/// A recording on a buffer without threads runs until it is stopped: its feeds stay open, so the
/// writer of a test's recording never ends by itself.
#[test]
fn a_buffer_without_threads_holds_the_feeds_until_the_recording_stops() {
    let ring = Arc::new(SharedRing::new(ByteSize::from_mib(1), TimeSpan::from_secs(30)));
    let mut live = Live::without_threads(ring, Arc::new(SessionSpecs::default()));
    let (video, video_out) = feed(4_096);
    let (audio, audio_out) = feed(4_096);
    super::feeds::start(&mut live, Feeds { video, audio: vec![(AudioTrackKind::Game, audio)] });
    assert!(!video_out.is_finished() && !audio_out.is_finished(), "the recording runs");
    super::feeds::stop(&mut live);
    assert!(video_out.is_finished() && audio_out.is_finished(), "the recording ends");
}

/// A buffer's parks and resumes keep its capture session (module doc, Park; `capture`, Why
/// kept): 20 of them start no session; a failed resume leaves it parked, not stopped, and the
/// next try resumes it; only the buffer's stop ends it.
#[test]
fn parks_and_resumes_keep_the_capture_session_and_a_failed_resume_leaves_it_parked() {
    let began = Timestamp::from_hns(50_000_000);
    let manual = ManualClock::new(began, WallTime::from_unix_millis(0));
    let clock = SharedClock::new(Arc::new(manual.clone()));
    let (settings, sighting) = (Settings::default(), sighting());
    let counters = Arc::new(StageCounters::default());
    let (events, _received) = mpsc::sync_channel(1);
    // Never written: the buffer runs without threads and its ring is the test's.
    let root = std::env::temp_dir().join(format!("bsp-engine-live-keep-{}", std::process::id()));
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    let start = LiveStart {
        settings: &settings,
        sighting: &sighting,
        game: None,
        hud: None,
        clock: &clock,
        counters: &counters,
        devices: &crate::devices::Devices::default(),
        events: &events,
        paths: &paths,
        ssd_block: crate::ring::spill::SSD_BLOCK,
    };
    let ring = Arc::new(SharedRing::new(ByteSize::from_mib(1), TimeSpan::from_secs(30)));
    let mut live = Live::without_threads(ring, Arc::new(SessionSpecs::default()));
    let log = live.fake_capture();
    let mut now = began;
    let mut switch = |live: &mut Live| {
        now = now + TimeSpan::from_secs(1);
        manual.set(now);
        live.park(&counters, now);
        assert_eq!(live.fake_capture_runs(), Some(false), "parked, not stopped");
        live.want_resume(now);
        now
    };
    for _ in 0..20 {
        switch(&mut live);
        assert!(live.follow_device(start).is_some(), "resumed");
        assert_eq!(live.fake_capture_runs(), Some(true), "running again");
    }
    assert_eq!(log.counts(), (1, 20, 0), "one session, 20 resumes, no stop");

    let at = switch(&mut live);
    live.refuse_resumes(1);
    assert_eq!(live.follow_device(start), None, "the first try, refused");
    assert_eq!(live.parked_since(), Some(at));
    assert_eq!(live.fake_capture_runs(), Some(false), "a failed resume leaves it parked");
    manual.set(at + TimeSpan::from_millis(500));
    assert!(live.follow_device(start).is_some(), "the second try resumes");
    assert_eq!(log.counts(), (1, 21, 0));

    live.stop(&counters);
    assert_eq!(log.counts(), (1, 21, 1), "the buffer's stop ends it");
}

/// A recording that waits for a parked buffer's resume whose tries are spent ends with the
/// capture's own reason, not a lost GPU (module doc, A recording waits).
#[test]
fn a_recording_waiting_for_a_resume_whose_tries_are_spent_ends_as_the_capture_lost() {
    let parked_at = Timestamp::from_hns(50_000_000);
    let manual = ManualClock::new(parked_at, WallTime::from_unix_millis(0));
    let clock = SharedClock::new(Arc::new(manual.clone()));
    let (settings, sighting) = (Settings::default(), sighting());
    let counters = Arc::new(StageCounters::default());
    let (events, _received) = mpsc::sync_channel(1);
    // Never written: the buffer runs without threads and its ring is the test's.
    let root = std::env::temp_dir().join(format!("bsp-engine-live-resume-{}", std::process::id()));
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    let start = LiveStart {
        settings: &settings,
        sighting: &sighting,
        game: None,
        hud: None,
        clock: &clock,
        counters: &counters,
        devices: &crate::devices::Devices::default(),
        events: &events,
        paths: &paths,
        ssd_block: crate::ring::spill::SSD_BLOCK,
    };
    let ring = Arc::new(SharedRing::new(ByteSize::from_mib(1), TimeSpan::from_secs(30)));
    let mut live = Live::without_threads(ring, Arc::new(SessionSpecs::default()));
    live.park(&counters, parked_at);
    live.want_resume(parked_at);
    live.refuse_resumes(REBUILD_TRIES);
    // A recording that starts while the buffer is parked waits for the resume.
    let (video, video_out) = feed(4_096);
    let (audio, audio_out) = feed(4_096);
    super::feeds::start(&mut live, Feeds { video, audio: vec![(AudioTrackKind::Game, audio)] });
    assert!(live.feed.is_some() && !live.audio_feeds.is_empty(), "both feeds wait");

    // Every try is refused; the last waits about two minutes after the first.
    for after in [0, 500, 1_500, 3_500, 7_500, 15_500, 31_500, 61_500, 91_500, 121_500] {
        manual.set(parked_at + TimeSpan::from_millis(after));
        assert_eq!(live.follow_device(start), None, "refused at {after} ms");
    }
    assert!(live.feed.is_some(), "the recording still waits");

    manual.set(parked_at + TimeSpan::from_secs(600));
    live.follow_device(start);
    let spent = live.encoder_health().failure().unwrap();
    assert!(spent.contains("did not come back after 10 tries"), "{spent}");
    assert!(live.feed.is_none() && video_out.is_finished(), "the recording ends");
    assert!(live.audio_feeds.is_empty() && audio_out.is_finished(), "its audio ends with it");
    let cut = video_out.cut().unwrap();
    assert_eq!(cut, Cut::CaptureLost);
}
