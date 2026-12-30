use bsp_model::clip::AudioTrackKind;
use bsp_model::game::GameId;
use bsp_model::stats::HealthIssue;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::ByteSize;

use super::*;

fn t(ms: i64) -> Timestamp {
    Timestamp::from_hns(ms * 10_000)
}

fn tick(health: &mut HealthMonitor, now: i64, capture: Option<CaptureHealth>) -> bool {
    health.update(&HealthInputs { now: t(now), capture, ..HealthInputs::default() })
}

#[test]
fn stuck_capture_is_raised_while_visible_and_cleared_by_a_frame() {
    let mut health = HealthMonitor::default();
    let capture =
        |visible, last| Some(CaptureHealth { visible, last_frame: t(last), uniform_for: None });
    assert!(!tick(&mut health, 2_900, capture(true, 0)));
    assert!(tick(&mut health, 3_000, capture(true, 0)), "3 s without a frame");
    assert_eq!(health.issues(), [HealthIssue::StuckCapture { for_span: TimeSpan::from_secs(3) }]);
    assert!(!tick(&mut health, 4_000, capture(true, 0)), "only the span grew");
    assert!(tick(&mut health, 5_000, capture(false, 0)), "a minimised window is not stuck");
    assert!(tick(&mut health, 6_000, capture(true, 0)));
    assert!(tick(&mut health, 6_100, capture(true, 6_050)), "a frame clears it");
    assert_eq!(health.issues(), []);
}

/// Regression for the gap PL-09 left open: a capture of one colour went unnoticed.
#[test]
fn black_capture_is_raised_after_ten_seconds_of_one_colour_and_cleared_by_content() {
    let mut health = HealthMonitor::default();
    let capture = |now: i64, uniform: Option<i64>, visible| {
        let uniform_for = uniform.map(TimeSpan::from_millis);
        Some(CaptureHealth { visible, last_frame: t(now - 16), uniform_for })
    };
    assert!(!tick(&mut health, 10_000, capture(10_000, Some(9_500), true)), "not yet");
    assert!(tick(&mut health, 11_000, capture(11_000, Some(10_000), true)), "10 s of one colour");
    assert_eq!(health.issues(), [HealthIssue::BlackCapture]);
    assert!(!tick(&mut health, 12_000, capture(12_000, Some(11_000), true)), "the run grew");
    assert!(tick(&mut health, 13_000, capture(13_000, None, true)), "content clears it");
    assert_eq!(health.issues(), []);
    assert!(!tick(&mut health, 14_000, capture(14_000, Some(30_000), false)), "hidden: no issue");
}

#[test]
fn a_stopped_capture_is_stuck_not_black_and_exclusive_fullscreen_explains_either() {
    let mut health = HealthMonitor::default();
    // Black frames for 10 s, then none for 3 s: stuck wins.
    let stopped = CaptureHealth {
        visible: true,
        last_frame: t(10_000),
        uniform_for: Some(TimeSpan::from_secs(10)),
    };
    assert!(tick(&mut health, 13_000, Some(stopped)));
    assert_eq!(health.issues(), [HealthIssue::StuckCapture { for_span: TimeSpan::from_secs(3) }]);
    let exclusive = |now, capture| HealthInputs {
        now: t(now),
        capture: Some(capture),
        exclusive_fullscreen: true,
        game_elevated: true,
        ..HealthInputs::default()
    };
    assert!(health.update(&exclusive(14_000, stopped)));
    let explained = [HealthIssue::ExclusiveFullscreen, HealthIssue::GameElevated];
    assert_eq!(health.issues(), explained, "the capture's issue, explained, first");
    let black = CaptureHealth { last_frame: t(14_990), ..stopped };
    assert!(!health.update(&exclusive(15_000, black)), "black, explained the same way");
    let fine = CaptureHealth { last_frame: t(15_990), uniform_for: None, ..stopped };
    assert!(health.update(&exclusive(16_000, fine)), "a capture that works raises nothing");
    assert_eq!(health.issues(), [HealthIssue::GameElevated]);
}

/// Regression for the gap PL-09 left open: a stuck capture was shown but never restarted.
#[test]
fn a_failing_capture_is_rebuilt_after_its_span_at_most_three_times_in_five_minutes() {
    let mut health = HealthMonitor::default();
    let stuck = Some(CaptureHealth { visible: true, last_frame: t(0), uniform_for: None });
    let mut rebuilds = Vec::new();
    for now in (1_000..=40_000).step_by(1_000) {
        tick(&mut health, now, stuck);
        if health.rebuild_due(t(now)) {
            rebuilds.push(now);
        }
        assert!(now < 3_000 || !health.issues().is_empty(), "the issue stays at {now}");
    }
    // Stuck from 3 s on; rebuilt 2 s after it came and 2 s after each rebuild, three times.
    assert_eq!(rebuilds, [5_000, 7_000, 9_000]);
    // A frame clears it; a new failure waits for its own span and for the budget's window.
    let fresh = Some(CaptureHealth { visible: true, last_frame: t(300_000), uniform_for: None });
    tick(&mut health, 300_500, fresh);
    assert!(!health.rebuild_due(t(300_500)), "no issue, no rebuild");
    // No frame after it: stuck again from 303 s on.
    let stuck_again = fresh;
    tick(&mut health, 303_000, stuck_again);
    assert!(!health.rebuild_due(t(303_000)), "the new issue has not stood yet");
    tick(&mut health, 305_000, stuck_again);
    assert!(health.rebuild_due(t(305_000)), "the 5 s rebuild left the window");
    tick(&mut health, 307_000, stuck_again);
    assert!(health.rebuild_due(t(307_000)), "so did the 7 s one");
    tick(&mut health, 309_000, stuck_again);
    assert!(health.rebuild_due(t(309_000)), "and the 9 s one");
    tick(&mut health, 311_000, stuck_again);
    assert!(!health.rebuild_due(t(311_000)), "three within five minutes again");
}

#[test]
fn a_capture_explained_by_exclusive_fullscreen_is_not_rebuilt() {
    let mut health = HealthMonitor::default();
    let stuck = Some(CaptureHealth { visible: true, last_frame: t(0), uniform_for: None });
    for now in (3_000..=20_000).step_by(1_000) {
        let inputs = HealthInputs {
            now: t(now),
            capture: stuck,
            exclusive_fullscreen: true,
            ..HealthInputs::default()
        };
        health.update(&inputs);
        assert!(!health.rebuild_due(t(now)), "at {now}");
    }
    assert_eq!(health.issues(), [HealthIssue::ExclusiveFullscreen]);
}

#[test]
fn encoder_audio_disk_gsi_and_elevation_issues_come_and_go_with_their_inputs() {
    let mut health = HealthMonitor::default();
    let lost = [AudioTrackKind::Microphone];
    let silent = GameId::new("cs2");
    let failing = HealthInputs {
        now: t(1_000),
        game_elevated: true,
        encoder_failure: Some("NVENC has no free session"),
        lost_audio: &lost,
        disk_low: Some(ByteSize::from_gib(3)),
        gsi_port_in_use: Some(52_317),
        silent_integration: Some(&silent),
        ..HealthInputs::default()
    };
    assert!(health.update(&failing));
    assert_eq!(
        health.issues(),
        [
            HealthIssue::GameElevated,
            HealthIssue::EncoderFailed { detail: "NVENC has no free session".to_owned() },
            HealthIssue::AudioDeviceLost { track: AudioTrackKind::Microphone },
            HealthIssue::DiskLow { free: ByteSize::from_gib(3) },
            HealthIssue::GsiPortInUse { port: 52_317 },
            HealthIssue::IntegrationSilent { game: GameId::new("cs2") },
        ]
    );
    let less_free = HealthInputs { disk_low: Some(ByteSize::from_gib(2)), ..failing };
    assert!(!health.update(&less_free), "a new free size is no transition");
    assert_eq!(health.issues()[3], HealthIssue::DiskLow { free: ByteSize::from_gib(2) });
    let device_back = HealthInputs { lost_audio: &[], ..less_free };
    assert!(health.update(&device_back));
    assert!(health.update(&HealthInputs { now: t(2_000), ..HealthInputs::default() }));
    assert_eq!(health.issues(), []);
}

/// A game track that records the whole PC sound is one note for as long as it runs, and
/// none while it records the game alone.
#[test]
fn a_game_track_with_the_whole_pc_sound_is_one_note_while_it_runs() {
    let mut health = HealthMonitor::default();
    let inputs = |now, whole| HealthInputs {
        now: t(now),
        game_audio_whole_system: whole,
        ..HealthInputs::default()
    };
    assert!(!health.update(&inputs(1_000, false)), "the game alone raises nothing");
    assert_eq!(health.issues(), []);
    assert!(health.update(&inputs(2_000, true)), "raised once");
    assert_eq!(health.issues(), [HealthIssue::GameAudioWholeSystem]);
    assert!(!health.update(&inputs(3_000, true)), "no second transition while it runs");
    assert!(health.update(&inputs(4_000, false)), "gone with the session");
    assert_eq!(health.issues(), []);
}

/// The session records another codec than the settings ask for. The issue stands for
/// as long as the session does and is a note, not a problem.
#[test]
fn a_codec_fallback_is_one_note_for_the_session() {
    use bsp_model::clip::VideoCodec::{Av1, Hevc};
    use bsp_model::control::codec_test::CodecVerdict;
    use bsp_model::control::{CodecSupport, EncodeSupport};

    use crate::devices::Asked;
    use crate::frame::encode::{EncoderHealth, Fallback};

    let encoder = EncoderHealth::default();
    let older = EncodeSupport {
        av1: CodecSupport::No,
        hevc: CodecSupport::TenBit,
        h264: CodecSupport::EightBit,
        ..EncodeSupport::default()
    };
    let of = |encode| Asked { luid: 7, driver: 1, encode };
    assert_eq!(encoder.choose(Hevc, of(older)), Hevc, "a codec the GPU has is taken");
    assert_eq!(encoder.fallback(), None);
    assert_eq!(encoder.choose(Av1, of(older)), Hevc, "AV1 falls back to HEVC");
    let missing = Fallback { wanted: Av1, used: Hevc, is_broken: false };
    assert_eq!((encoder.fallback(), encoder.asked()), (Some(missing), of(older)));
    // A codec the test found broken falls back too, and the issue tells the two apart.
    let mut failed = EncodeSupport { av1: CodecSupport::TenBit, ..older };
    failed.tests.set(Av1, CodecVerdict::PlaybackFailed);
    let other = EncoderHealth::default();
    assert_eq!(other.choose(Av1, of(failed)), Hevc);
    assert_eq!(other.fallback(), Some(Fallback { is_broken: true, ..missing }));
    // A GPU that names no codec keeps the choice: the open then says why it fails.
    assert_eq!(EncoderHealth::default().choose(Av1, Asked::default()), Av1);

    let mut health = HealthMonitor::default();
    let inputs = |now| HealthInputs {
        now: t(now),
        codec_fallback: encoder.fallback(),
        ..HealthInputs::default()
    };
    assert!(health.update(&inputs(1_000)), "raised once");
    let issue = HealthIssue::CodecFallback { wanted: Av1, used: Hevc, broken: false };
    assert_eq!(health.issues(), std::slice::from_ref(&issue));
    assert!(issue.is_note());
    assert!(!health.update(&inputs(2_000)), "no second transition while the session runs");
    assert!(health.update(&HealthInputs { now: t(3_000), ..HealthInputs::default() }));
    assert_eq!(health.issues(), []);
}

#[test]
fn the_encoder_restarts_at_most_three_times_a_minute() {
    let mut budget = RestartBudget::default();
    assert!(budget.take(t(0)));
    assert!(budget.take(t(10_000)));
    assert!(budget.take(t(20_000)));
    assert!(!budget.take(t(30_000)), "a fourth try within the minute");
    assert!(!budget.take(t(59_999)));
    assert!(budget.take(t(60_000)), "the first try left the window");
    assert!(!budget.take(t(60_001)));
}

#[test]
fn a_lost_device_is_rebuilt_at_once_then_with_doubling_waits_and_given_up_after_ten_tries() {
    let lost = t(5_000);
    // Each try's due time after the loss: 0, 0.5, 1.5, 3.5, 7.5, 15.5, 31.5, 61.5, 91.5, 121.5 s.
    let due = [0, 500, 1_500, 3_500, 7_500, 15_500, 31_500, 61_500, 91_500, 121_500];
    for (tries, after) in (0_u32..).zip(due) {
        let at = |ms: i64| device_rebuild(lost, tries, t(5_000 + ms));
        assert_eq!(at(after), RebuildStep::Try, "try {tries} at {after} ms");
        if after > 0 {
            assert_eq!(at(after - 1), RebuildStep::Wait, "try {tries} before {after} ms");
        }
    }
    assert_eq!(device_rebuild(lost, REBUILD_TRIES, t(5_000)), RebuildStep::GiveUp);
    assert_eq!(device_rebuild(lost, REBUILD_TRIES, t(1_000_000)), RebuildStep::GiveUp);
}

#[test]
fn a_budget_counts_within_its_own_window() {
    let mut budget = RestartBudget::within(REBUILD_WINDOW);
    for at in [0, 1_000, 2_000] {
        assert!(budget.take(t(at)));
    }
    assert!(!budget.take(t(61_000)), "a minute is not the capture's window");
    assert!(!budget.take(t(299_999)));
    assert!(budget.take(t(300_000)), "five minutes after the first");
}

/// The settings mark sharper regions and the session's encoder takes no map. A note for
/// as long as that holds, gone when the regions go or an encoder takes them.
#[test]
fn regions_an_encoder_cannot_take_are_one_note() {
    use bsp_model::clip::VideoCodec::H264;

    use crate::frame::encode::EncoderHealth;

    let encoder = EncoderHealth::default();
    encoder.set_regions_off(Some(H264));
    let mut health = HealthMonitor::default();
    let inputs = |now| HealthInputs {
        now: t(now),
        regions_off: encoder.regions_off(),
        ..HealthInputs::default()
    };
    assert!(health.update(&inputs(1_000)));
    let issue = HealthIssue::SharpRegionsOff { codec: H264 };
    assert_eq!(health.issues(), std::slice::from_ref(&issue));
    assert!(issue.is_note());
    encoder.set_regions_off(None);
    assert!(health.update(&inputs(3_000)));
    assert_eq!(health.issues(), []);
}

/// The session records 4:4:4 only where its codec is one this GPU encodes in 4:4:4 and
/// the player said it plays that on this GPU with this driver; every other wish records 4:2:0
/// and says why, as one note.
#[test]
fn full_chroma_is_recorded_only_where_this_gpu_and_driver_also_play_it() {
    use bsp_model::clip::VideoCodec::{Av1, H264, Hevc};
    use bsp_model::control::{
        AskedDecoder, CodecSupport, EncodeSupport, FullChroma, PlaybackSupport,
    };
    use bsp_model::stats::FullChromaBlock;

    use crate::devices::Asked;
    use crate::frame::encode::{ChromaGpu, EncoderHealth};

    let encode = EncodeSupport {
        av1: CodecSupport::TenBit,
        hevc: CodecSupport::TenBit,
        h264: CodecSupport::EightBit,
        full_chroma: FullChroma {
            av1: CodecSupport::No,
            hevc: CodecSupport::TenBit,
            h264: CodecSupport::EightBit,
        },
        ..EncodeSupport::default()
    };
    let plays = FullChroma { hevc: CodecSupport::TenBit, ..FullChroma::default() };
    let answer = |driver| {
        let (gpu, asked) = ("GPU".to_owned(), AskedDecoder::Windows);
        PlaybackSupport { gpu, driver, asked, full_chroma: plays }
    };
    let gpu = ChromaGpu { name: "GPU", driver: 7, converts: true };
    let decide = |wanted, codec, gpu, playback: &[PlaybackSupport]| {
        let health = EncoderHealth::default();
        assert_eq!(health.choose(codec, Asked { encode, ..Asked::default() }), codec);
        (health.choose_chroma(wanted, codec, gpu, playback), health.chroma_block())
    };
    let known = [answer(7)];
    assert_eq!(decide(true, Hevc, gpu, &known), (true, None));
    assert_eq!(decide(false, Hevc, gpu, &known), (false, None), "not asked for: no note");
    // The encoder would, the decoder does not: H.264 4:4:4 would not play.
    assert_eq!(decide(true, H264, gpu, &known), (false, Some(FullChromaBlock::Codec(H264))));
    assert_eq!(decide(true, Av1, gpu, &known), (false, Some(FullChromaBlock::Codec(Av1))));
    // No answer, one for another driver, one for another GPU, an unknown driver version.
    let unknown = Some(FullChromaBlock::PlaybackUnknown);
    assert_eq!(decide(true, Hevc, gpu, &[]), (false, unknown));
    assert_eq!(decide(true, Hevc, gpu, &[answer(6)]), (false, unknown));
    assert_eq!(decide(true, Hevc, ChromaGpu { name: "Other", ..gpu }, &known), (false, unknown));
    assert_eq!(decide(true, Hevc, ChromaGpu { driver: 0, ..gpu }, &[answer(0)]), (false, unknown));
    let no_convert = ChromaGpu { converts: false, ..gpu };
    assert_eq!(decide(true, Hevc, no_convert, &known), (false, Some(FullChromaBlock::Conversion)));

    let mut health = HealthMonitor::default();
    let inputs =
        HealthInputs { now: t(1_000), full_chroma_off: unknown, ..HealthInputs::default() };
    assert!(health.update(&inputs), "raised once");
    let issue = HealthIssue::FullChromaOff { why: FullChromaBlock::PlaybackUnknown };
    assert_eq!(health.issues(), std::slice::from_ref(&issue));
    assert!(issue.is_note());
}
