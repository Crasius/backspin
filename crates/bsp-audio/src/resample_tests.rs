use std::f64::consts::TAU;

use bsp_model::time::{Clock, QpcClock};

use super::*;

/// Stereo input at `rate`: a 1 kHz sine left, a 440 Hz sine right, one second long.
#[expect(clippy::cast_possible_truncation, reason = "test samples are stored as f32")]
fn two_tones(rate: u32, frames: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames * 2);
    for n in 0..frames {
        let t = f64::from(u32::try_from(n).unwrap()) / f64::from(rate);
        out.push((0.5 * (TAU * 1000.0 * t).sin()) as f32);
        out.push((0.25 * (TAU * 440.0 * t).sin()) as f32);
    }
    out
}

#[test]
fn sines_come_out_on_the_exact_48k_output_times() {
    for rate in [44_100, 16_000, 22_050, 32_000, 88_200, 96_000, 192_000] {
        let mut resampler = Resampler::new(rate).unwrap();
        let input = two_tones(rate, usize::try_from(rate).unwrap());
        let mut out = Vec::new();
        for piece in input.chunks(2 * 480) {
            out.extend_from_slice(resampler.process(piece));
        }
        let frames = out.len() / 2;
        // The output lags the input by the kernel's half width; nearly a second must be there.
        assert!(frames > 47_000, "{rate} Hz: {frames} frames");
        let mut worst = 0.0_f64;
        // Skip the start, where the kernel still reads the silence before the stream.
        for (m, &[got_left, got_right]) in out.as_chunks::<2>().0.iter().enumerate().skip(200) {
            let t = f64::from(u32::try_from(m).unwrap()) / 48_000.0;
            let left = 0.5 * (TAU * 1000.0 * t).sin();
            let right = 0.25 * (TAU * 440.0 * t).sin();
            worst = worst.max((f64::from(got_left) - left).abs());
            worst = worst.max((f64::from(got_right) - right).abs());
        }
        assert!(worst < 5e-4, "{rate} Hz: worst error {worst}");
    }
}

#[test]
fn any_split_of_the_input_gives_the_same_output() {
    let input = two_tones(44_100, 20_000);
    let mut whole = Resampler::new(44_100).unwrap();
    let expected = whole.process(&input).to_vec();
    let mut pieces = Resampler::new(44_100).unwrap();
    let mut got = Vec::new();
    let mut rest = input.as_slice();
    for size in [1, 7, 441, 4096, 5000].iter().cycle() {
        if rest.is_empty() {
            break;
        }
        let (now, later) = rest.split_at((size * 2).min(rest.len()));
        got.extend_from_slice(pieces.process(now));
        rest = later;
    }
    assert_eq!(got, expected);
}

#[test]
fn dc_passes_with_unity_gain() {
    let mut resampler = Resampler::new(44_100).unwrap();
    let out = resampler.process(&vec![0.25; 2 * 4410]).to_vec();
    for sample in out.iter().skip(2 * 100) {
        assert!((sample - 0.25).abs() < 1e-6, "{sample}");
    }
}

#[test]
fn the_split_sum_matches_the_plain_sum_with_and_without_a_remainder() {
    for taps in [4, 7, 48, 90] {
        let kernel: Vec<f32> =
            (0..taps).map(|k| 1.0 / f32::from(u8::try_from(k + 2).unwrap())).collect();
        let window: Vec<f32> =
            (0..2 * taps).map(|i| f32::from(u8::try_from(i % 13).unwrap()) - 6.0).collect();
        let (mut left, mut right) = (0.0_f32, 0.0_f32);
        for (c, &[l, r]) in kernel.iter().zip(window.as_chunks::<2>().0) {
            left += c * l;
            right += c * r;
        }
        let [got_left, got_right] = convolve(&kernel, &window);
        assert!((got_left - left).abs() < 1e-5, "{taps} taps: left {got_left} against {left}");
        assert!((got_right - right).abs() < 1e-5, "{taps} taps: right {got_right} against {right}");
    }
}

#[test]
fn rates_without_a_bounded_phase_count_are_refused() {
    assert!(matches!(Resampler::new(0), Err(AudioError::UnsupportedRate(0))));
    // 44 056 Hz against 48 kHz needs 6000 phases.
    assert!(matches!(Resampler::new(44_056), Err(AudioError::UnsupportedRate(44_056))));
    assert!(Resampler::new(11_025).is_ok());
}

#[test]
#[ignore = "bench: release mode on request, `cargo test --release -p bsp-audio --lib -- --ignored \
            bench --nocapture`"]
fn bench_resample_cost() {
    const SECONDS: u32 = 10;
    for rate in [44_100, 16_000, 96_000] {
        let input = two_tones(rate, usize::try_from(rate * SECONDS).unwrap());
        // 10 ms per call, the size of a WASAPI period.
        let piece = usize::try_from(rate / 100).unwrap() * 2;
        let took = (0..5)
            .map(|_| {
                let mut resampler = Resampler::new(rate).unwrap();
                let start = QpcClock.now();
                for chunk in input.chunks(piece) {
                    std::hint::black_box(resampler.process(std::hint::black_box(chunk)));
                }
                QpcClock.now().since(start)
            })
            .min()
            .unwrap();
        let ms = took.as_secs_f64() * 1_000.0 / f64::from(SECONDS);
        println!("resample {rate} Hz to 48 kHz: {ms:.3} ms per second of audio");
    }
}
