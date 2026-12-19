use super::Stretch;

const RATE: u32 = 48_000;
/// One window at 48 kHz: the "one block" the lengths may be off by.
const WINDOW_FRAMES: usize = 960;
const TONE: f32 = 440.0;
const AMPLITUDE: f32 = 0.5;
/// One second of the tone: 440 whole periods, so the input ends on a zero crossing.
const INPUT_FRAMES: usize = 48_000;
const STRETCHED: [u16; 5] = [50, 75, 125, 150, 200];

/// The tone's sample `frame` on both channels.
fn tone(frame: usize) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "test frames stay far below 2^24")]
    let t = frame as f32 / RATE as f32;
    AMPLITUDE * (std::f32::consts::TAU * TONE * t).sin()
}

/// The tone through a stretch at `percent`, fed as the mixer feeds it (as much as it needs, then
/// the end) and taken in 10 ms buffers; the left channel of everything it gave.
fn stretch_tone(percent: u16) -> Vec<f32> {
    let mut stretch = Stretch::new(RATE);
    stretch.reset(percent);
    let mut fed = 0;
    let mut out = Vec::new();
    let mut buffer = vec![0.0; 480 * 2];
    loop {
        let written = stretch.take(&mut buffer);
        out.extend(buffer[..written * 2].chunks(2).map(|frame| frame[0]));
        if written == 480 {
            continue;
        }
        if stretch.exhausted() {
            return out;
        }
        let wanted = stretch.need().min(stretch.room()).min(INPUT_FRAMES - fed);
        if wanted == 0 {
            stretch.end();
            continue;
        }
        let slice = stretch.feed(wanted);
        for (i, frame) in slice.chunks_mut(2).enumerate() {
            frame[0] = tone(fed + i);
            frame[1] = tone(fed + i);
        }
        fed += wanted;
    }
}

#[test]
fn the_output_is_the_input_over_the_speed_within_one_window() {
    for percent in STRETCHED {
        let out = stretch_tone(percent);
        let expected = INPUT_FRAMES * 100 / usize::from(percent);
        assert!(out.len().abs_diff(expected) <= WINDOW_FRAMES, "{percent} %: {}", out.len());
    }
}

#[test]
fn the_pitch_stays_the_tones_zero_crossings_within_two_percent() {
    for percent in STRETCHED {
        let out = stretch_tone(percent);
        // The steady part: a window in from both ends.
        let steady = &out[WINDOW_FRAMES..out.len() - WINDOW_FRAMES];
        let crossings = steady.windows(2).filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0)).count();
        #[expect(clippy::cast_precision_loss, reason = "counts of a few thousand")]
        let heard = crossings as f32 / 2.0 / (steady.len() as f32 / RATE as f32);
        let off = (heard - TONE).abs() / TONE;
        assert!(off < 0.02, "{percent} %: {heard} Hz");
    }
}

#[test]
fn no_join_clicks_every_sample_step_stays_near_the_tones_own() {
    // The steepest step of the tone itself: amplitude times the phase step per frame.
    let own = AMPLITUDE * std::f32::consts::TAU * TONE / 48_000.0;
    for percent in STRETCHED {
        let out = stretch_tone(percent);
        let step = out.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max);
        assert!(step <= 1.5 * own, "{percent} %: a step of {step} against the tone's {own}");
        // And the level holds: aligned windows add up to the input's.
        let peak = out[WINDOW_FRAMES..out.len() - WINDOW_FRAMES]
            .iter()
            .fold(0.0, |a: f32, b| a.max(b.abs()));
        assert!((peak - AMPLITUDE).abs() < 0.05, "{percent} %: peak {peak}");
    }
}

#[test]
fn a_reset_starts_the_next_segment_clean() {
    let mut stretch = Stretch::new(RATE);
    stretch.reset(150);
    let fed = stretch.need();
    stretch.feed(fed).fill(0.25);
    let mut buffer = vec![0.0; 480 * 2];
    assert!(stretch.take(&mut buffer) > 0);
    stretch.reset(50);
    assert_eq!(stretch.take(&mut buffer), 0, "nothing of the old segment is left");
    assert!(stretch.need() > 0 && !stretch.exhausted());
}
