//! Must-tests of the latch (module doc, Signal, Ease, Scope) on chosen thumbnails.

use std::sync::Arc;

use super::*;

/// A 160 x 90 thumbnail (1440p's block grid) whose first `bright` blocks have the alpha byte
/// `alpha` and the rest `rest`.
fn thumbnail(bright: usize, alpha: u8, rest: u8) -> Vec<u8> {
    (0..160 * 90).flat_map(|i| [40, 40, 40, if i < bright { alpha } else { rest }]).collect()
}

fn highlights(data: &[u8]) -> Highlights {
    Highlights::of(FrameView {
        width: 160,
        height: 90,
        stride: 640,
        layout: PixelLayout::Bgra8,
        data,
    })
}

fn at(ms: i64) -> Timestamp {
    Timestamp::from_hns(TimeSpan::from_millis(ms).as_hns())
}

/// 2.0 times the white, as the alpha byte.
const TWICE: u8 = 2 * ALPHA_PER_WHITE;

#[test]
fn eight_blocks_over_the_white_latch_and_seven_do_not() {
    let latch = ToneLatch::default();
    latch.observe(at(0), true, highlights(&thumbnail(7, TWICE, 50)));
    assert_eq!(latch.state(at(10_000)), ToneState::SDR, "seven blocks");
    latch.observe(at(500), true, highlights(&thumbnail(8, TWICE, 50)));
    assert_eq!(latch.state(at(500 + 500)), ToneState::HDR, "eight blocks, eased");
}

#[test]
fn a_whole_frame_just_below_the_threshold_does_not_latch() {
    let latch = ToneLatch::default();
    // 1.09 times the white in every block, and blocks at exactly 1.10.
    latch.observe(at(0), true, highlights(&thumbnail(0, 0, 109)));
    latch.observe(at(500), true, highlights(&thumbnail(0, 0, OVER_WHITE)));
    assert_eq!(latch.state(at(10_000)), ToneState::SDR);
}

#[test]
fn a_bgra8_capture_never_latches_and_logs_nothing() {
    let latch = ToneLatch::default();
    latch.observe(at(0), false, highlights(&thumbnail(14_400, u8::MAX, u8::MAX)));
    assert_eq!(latch.state(at(10_000)), ToneState::SDR);
    assert!(!latch.hdr.load(Ordering::Relaxed));
}

#[test]
fn the_latch_stays_through_dark_frames_and_never_switches_back() {
    let latch = ToneLatch::default();
    latch.observe(at(0), true, highlights(&thumbnail(100, u8::MAX, 50)));
    for ms in (500..20_000).step_by(500) {
        latch.observe(at(ms), true, highlights(&thumbnail(0, 0, 0)));
    }
    assert_eq!(latch.state(at(20_000)), ToneState::HDR);
    assert_eq!(latch.brightest.load(Ordering::Relaxed), u8::MAX, "the run's brightest block");
}

/// The ease (module doc, Ease): from the latching frame's time, smoothstep over 500 ms.
#[test]
fn the_state_eases_from_sdr_to_hdr_over_500_ms_from_the_latching_frame() {
    let latch = ToneLatch::default();
    latch.observe(at(1_000), true, highlights(&thumbnail(8, TWICE, 0)));
    assert_eq!(latch.state(at(1_000)), ToneState::SDR, "the latching frame itself");
    assert_eq!(latch.state(at(1_125)), ToneState::between(0.156_25));
    assert_eq!(latch.state(at(1_250)), ToneState::between(0.5));
    assert_eq!(latch.state(at(1_500)), ToneState::HDR);
    // A later latch does not restart it.
    latch.observe(at(5_000), true, highlights(&thumbnail(8, TWICE, 0)));
    assert_eq!(latch.state(at(5_100)), ToneState::HDR);
}

/// The latch belongs to the run (module doc, Scope): the conversion thread of a rebuilt session
/// gets the same one and goes on in its state; a new run's starts in the SDR state.
#[test]
fn the_run_keeps_its_latch_across_sessions_and_a_new_run_starts_open() {
    let run = Arc::new(ToneLatch::default());
    let before_rebuild = Arc::clone(&run);
    before_rebuild.observe(at(0), true, highlights(&thumbnail(8, TWICE, 0)));
    drop(before_rebuild);
    let after_rebuild = Arc::clone(&run);
    assert_eq!(after_rebuild.state(at(60_000)), ToneState::HDR);
    let next_run = ToneLatch::default();
    assert_eq!(next_run.state(at(60_000)), ToneState::SDR);
}

#[test]
fn padded_rows_are_read_within_the_thumbnail_width() {
    // 176 texels a row, the 16 past the width all over the white: they are padding.
    let data: Vec<u8> =
        (0..176 * 90).flat_map(|i| [0, 0, 0, if i % 176 >= 160 { u8::MAX } else { 0 }]).collect();
    let view =
        FrameView { width: 160, height: 90, stride: 704, layout: PixelLayout::Bgra8, data: &data };
    assert_eq!(Highlights::of(view), Highlights::default());
}
