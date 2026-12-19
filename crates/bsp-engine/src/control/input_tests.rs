//! A clip's input track at the engine level (rule `testing`; `crate::clips::input`): a manual
//! clip cut through the real control and disk paths on the detector tests' harness
//! (`detect_tests`), with an input log the test feeds.

use std::path::PathBuf;
use std::time::Duration;

use bsp_input::LogReader;
use bsp_input::file::LEAD_MS;
use bsp_input::synthetic;
use bsp_model::clip::ClipKind;
use bsp_model::time::TimeSpan;
use bsp_store::library;
use bsp_store::library::input::input_path;
use bsp_testkit::Watchdog;

use super::clips;
use super::detect_tests::{Harness, at, settings};
use crate::clips::input::tests::{log, logged, read_beside};

/// A log that the made-up input of the session's seconds 100 to 131 went through: the
/// harness's clock and the feed's stamps are one timeline, and the log began at 100 s.
fn fed_log() -> LogReader {
    assert_eq!(synthetic::ORIGIN, at(100));
    let (mut writer, reader) = log();
    synthetic::feed(&mut writer, 0, 31_000, 3);
    reader
}

/// Cuts a manual clip of the last 10 s at 130 s and returns its video and its duration.
fn clip_at_130(harness: &mut Harness) -> (PathBuf, TimeSpan) {
    clips::save_manual(&mut harness.control, Some(TimeSpan::from_secs(10)), at(130)).unwrap();
    let sidecar = harness.clips(ClipKind::Manual, 1).remove(0);
    let entries = library::scan(&harness.control.paths).entries;
    let entry = entries.into_iter().find(|entry| entry.id == sidecar.id).unwrap();
    (entry.video_path, sidecar.duration)
}

#[test]
fn a_clips_input_track_covers_its_lead_and_its_video_and_nothing_else() {
    let _watchdog = Watchdog::new("clip input", Duration::from_secs(60));
    let mut harness = Harness::session("clip-input", "the-finals", settings());
    harness.stream();
    harness.run_to(at(130));
    let reader = fed_log();
    harness.control.input = Some(reader.clone());

    let (video, duration) = clip_at_130(&mut harness);
    let (header, track) = read_beside(&video);
    assert_eq!((header.lead_ms, header.keys_recorded), (LEAD_MS, true));
    // The clip starts at the keyframe at 120 s; its track 5 s before, and ends with the video.
    let zero = at(115);
    let whole_ms = (duration.as_hns() + 9_999) / 10_000;
    let end = at(120) + TimeSpan::from_millis(whole_ms);
    let whole = logged(&reader, zero, zero, end);
    assert!(whole.mouse.len() > 10_000 && whole.keys.len() > 20, "the feed moved and pressed");
    assert_eq!((&track.mouse, &track.keys), (&whole.mouse, &whole.keys));
    assert_eq!((track.buttons, &track.held), (whole.buttons, &whole.held));
    let after = logged(&reader, zero, end, end + TimeSpan::from_millis(500));
    assert!(!after.mouse.is_empty(), "the log went on after the clip's end");
    harness.end();
}

#[test]
fn a_session_without_input_recording_or_without_a_log_writes_no_input_track() {
    let _watchdog = Watchdog::new("clip without input", Duration::from_secs(60));
    for (name, handed, recorded) in [("off", true, false), ("no-log", false, true)] {
        let mut settings = settings();
        settings.recording.input = recorded;
        let mut harness = Harness::session(&format!("clip-input-{name}"), "the-finals", settings);
        harness.stream();
        harness.run_to(at(130));
        harness.control.input = handed.then(fed_log);
        let (video, _) = clip_at_130(&mut harness);
        assert!(!input_path(&video).exists(), "{name}");
        harness.end();
    }
}
