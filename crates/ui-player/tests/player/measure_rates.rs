//! Frames shown against frames due on the real clock and the real adapter, for the numbers of a
//! performance report. The behaviour itself is proven on the test's clock (`rates`).

use bsp_media::test_support::{FRAMES, TempDir, write_clip};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};
use ui_player::{PlayerState, Rate};

use crate::support::{Rig, Run};

/// Waits until `until` on the real clock, the way a display waits for its next refresh. It
/// spins: a timed wait ends on the system timer's tick, far coarser than a 165 Hz refresh.
fn idle_until(until: Timestamp) {
    while until.since(QpcClock.now()) > TimeSpan::ZERO {
        std::thread::yield_now();
    }
}

/// Plays at `rate` on the real clock, the UI drawing once per refresh of a display at `hz` (or
/// later, when a frame takes longer), until the clip ends or `limit` of real time passed.
fn play_on_a_display(rig: &mut Rig, rate: Rate, hz: u16, limit: TimeSpan) -> Run {
    ui_player::set_display_hz(&rig.harness.ctx, f32::from(hz));
    let before = rig.painted.lock().unwrap().uploads.len();
    let refresh = TimeSpan::from_hns(10_000_000 / i64::from(hz));
    let start = rig.player().position();
    rig.player().set_rate(rate);
    let started = QpcClock.now();
    let (mut last, mut next, mut drawn) = (started, started, 0);
    let (mut max_lag, mut still, mut changed) = (TimeSpan::ZERO, TimeSpan::ZERO, started);
    let mut on_screen = rig.player().shown().map(|shown| shown.index);
    while rig.player().state() == PlayerState::Playing && last.since(started) < limit {
        next = next + refresh;
        idle_until(next);
        let now = QpcClock.now();
        rig.clock.advance(now.since(last));
        last = now;
        rig.harness.step();
        drawn += 1;
        let (position, shown) = (rig.player().position(), rig.player().shown());
        if let Some(shown) = shown {
            max_lag = max_lag.max(position - shown.at);
        }
        if shown.map(|shown| shown.index) != on_screen {
            on_screen = shown.map(|shown| shown.index);
            changed = now;
        }
        still = still.max(now.since(changed));
    }
    let took = QpcClock.now().since(started);
    let end = rig.player().position();
    let frame = rig.player().clip().unwrap().frame_rate.frame_duration();
    // The frames presented after the start frame up to the end position; at the clip's end
    // the position stands one frame after the last one's start.
    let span = u64::try_from((end - start).as_hns()).unwrap_or(0);
    let frames = span / u64::try_from(frame.as_hns()).unwrap();
    let ended = u64::from(rig.player().state() == PlayerState::Ended);
    let due = usize::try_from(frames.saturating_sub(ended)).unwrap();
    let painted = rig.painted.lock().unwrap();
    let mut shown: Vec<usize> = painted.uploads[before..].iter().map(|upload| upload.0).collect();
    assert!(shown.is_sorted(), "forward only: {shown:?}");
    shown.dedup();
    Run { shown: shown.len(), due, drawn, took, max_lag, still }
}

/// The 1440p clips of the measurements in `tmp/still-1440p/` (never committed; how to make them:
/// `crates/bsp-decode/tests/fixtures/README.md`).
fn clip_1440p(name: &str) -> Option<std::path::PathBuf> {
    let root = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR")?)
        .join("../../tmp/still-1440p");
    let path = root.join(format!("{name}.mp4"));
    path.is_file().then_some(path)
}

#[test]
#[ignore = "measure: the real clock and the real adapter, for the numbers of a performance report"]
fn frames_shown_against_frames_due_on_the_gpu() {
    let dir = TempDir::new("measure");
    let fixture = dir.join("clip.mp4");
    write_clip(&fixture, &[AudioTrackKind::Game], None);
    let mut clips = vec![(format!("fixture ({FRAMES} frames, 320x180)"), fixture)];
    for name in ["av1", "hevc", "h264", "hevc444"] {
        clips.extend(clip_1440p(name).map(|path| (format!("{name} 1440p"), path)));
    }
    for (name, path) in &clips {
        for (hz, rate) in [(165, Rate::Forward1), (165, Rate::Forward2), (165, Rate::Forward4)] {
            let mut rig = Rig::open_for_measuring(path);
            let run = play_on_a_display(&mut rig, rate, hz, TimeSpan::from_secs(10));
            let Run { shown, due, drawn, took, max_lag, still } = run;
            let (ms, lag, still) = (took.as_millis(), max_lag.as_millis(), still.as_millis());
            eprintln!(
                "{name}, {rate:?} on {hz} Hz: {shown} of {due} frames shown, {drawn} UI frames \
                 in {ms} ms, lag at most {lag} ms, still at most {still} ms"
            );
        }
    }
}
