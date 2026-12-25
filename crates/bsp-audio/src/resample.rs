//! A polyphase windowed-sinc resampler from any common device rate to 48 kHz stereo.
//!
//! Only the microphone needs it: loopback streams are requested at 48 kHz float and the audio
//! engine converts them. A microphone's shared-mode mix format is whatever the device runs at
//! (44.1, 16 or 96 kHz are common), so its gap-free stream is converted here.
//!
//! - **Exact time.** Output frame `m` is the input interpolated at input position
//!   `m * in_rate / 48000`, stepped as an exact rational, so output frame `m` sits at
//!   `start + m / 48000` with no drift and no fixed delay to compensate. The cost is latency:
//!   an output frame waits for `half` input frames after its position.
//! - **Filter.** One phase per distinct fractional position (`48000 / gcd` phases; 160 for
//!   44.1 kHz), each a Kaiser-windowed sinc (beta 8, about 80 dB stopband) of `2 * half` taps,
//!   normalised to unity gain at DC. The cutoff sits at 90 % of the lower Nyquist frequency;
//!   when downsampling the kernel widens by the ratio, so the transition band stays as sharp in
//!   output terms. For 44.1 kHz that is 48 taps, about 2.3 M multiply-adds per second per
//!   channel; for 96 kHz 96 taps.
//! - **Cost.** Each output frame's sum is split into four parts per channel (`convolve`), so the
//!   additions overlap instead of each waiting for the one before. Per second of audio, optimised,
//!   measured on a Ryzen 9 9950X3D (`resample_cost`, module `measure_tests`): 44.1 kHz 0.64 ms
//!   before, 0.36 ms after; 96 kHz 1.22 ms before, 0.60 ms after. Against the recorder's 33 ms of CPU per second
//!   both are now below 2 %, so explicit SIMD behind a run-time CPU check is not taken.
//! - **Bounded.** Rates whose ratio needs more than [`MAX_PHASES`] phases are refused (no
//!   standard rate does: 11 025 Hz needs 640). Buffers are sized at construction for inputs of
//!   up to [`MAX_INPUT_FRAMES`]; larger inputs work but grow them once.

use crate::CHANNELS;
use crate::error::AudioError;

/// The output rate.
const OUT_RATE: u64 = 48_000;
/// The most phases (distinct fractional positions) a resampler may need.
pub const MAX_PHASES: u64 = 1024;
/// The input size per call the buffers are sized for.
pub const MAX_INPUT_FRAMES: usize = 4096;
/// Zero crossings of the sinc on each side when upsampling.
const HALF_TAPS: f64 = 24.0;
const KAISER_BETA: f64 = 8.0;
const ROLLOFF: f64 = 0.9;

/// Converts a gap-free interleaved stereo stream at one rate to 48 kHz.
#[derive(Clone, Debug)]
pub struct Resampler {
    /// Input frames per output frame as `num / den`.
    num: u64,
    den: u64,
    half: usize,
    taps: usize,
    /// `den` phases of `taps` coefficients each.
    coeffs: Vec<f32>,
    /// Interleaved input frames; `history[0]` is input frame `base`.
    history: Vec<f32>,
    base: i64,
    /// The input position of the next output frame: `next_int + next_phase / den`.
    next_int: i64,
    next_phase: u64,
    out: Vec<f32>,
}

impl Resampler {
    pub fn new(in_rate: u32) -> Result<Self, AudioError> {
        let rate = u64::from(in_rate);
        if rate == 0 {
            return Err(AudioError::UnsupportedRate(in_rate));
        }
        let g = gcd(rate, OUT_RATE);
        let (num, den) = (rate / g, OUT_RATE / g);
        if den > MAX_PHASES {
            return Err(AudioError::UnsupportedRate(in_rate));
        }
        #[expect(clippy::cast_precision_loss, reason = "sample rates are far below 2^52")]
        let scale = (OUT_RATE as f64 / rate as f64).min(1.0);
        #[expect(clippy::cast_possible_truncation, reason = "at most a few hundred taps")]
        #[expect(clippy::cast_sign_loss, reason = "a positive count")]
        let half = (HALF_TAPS / scale).ceil() as usize;
        let taps = 2 * half;
        let coeffs = design(den, half, scale * 0.5 * ROLLOFF);
        let mut history = Vec::with_capacity((MAX_INPUT_FRAMES + taps) * CHANNELS);
        // The frames before the stream starts are silence.
        history.resize((half - 1) * CHANNELS, 0.0);
        let most_out = MAX_INPUT_FRAMES * usize::try_from(den.div_ceil(num)).unwrap_or(1) + 2;
        Ok(Self {
            num,
            den,
            half,
            taps,
            coeffs,
            history,
            base: -i64::try_from(half - 1).unwrap_or(0),
            next_int: 0,
            next_phase: 0,
            out: Vec::with_capacity(most_out * CHANNELS),
        })
    }

    /// Appends `input` (interleaved stereo at the source rate) and returns every 48 kHz frame
    /// that is now complete.
    pub fn process(&mut self, input: &[f32]) -> &[f32] {
        self.history.extend_from_slice(input);
        self.out.clear();
        let available = self.base + to_i64(self.history.len() / CHANNELS);
        let half = to_i64(self.half);
        while self.next_int + half < available {
            let first = usize::try_from(self.next_int - half + 1 - self.base).unwrap_or(0);
            let phase = usize::try_from(self.next_phase).unwrap_or(0);
            let kernel = &self.coeffs[phase * self.taps..(phase + 1) * self.taps];
            let window = &self.history[first * CHANNELS..(first + self.taps) * CHANNELS];
            let [left, right] = convolve(kernel, window);
            self.out.push(left);
            self.out.push(right);
            self.next_phase += self.num;
            self.next_int += i64::try_from(self.next_phase / self.den).unwrap_or(0);
            self.next_phase %= self.den;
        }
        // Keep only the frames the next output still reads.
        let keep_from = self.next_int - half + 1 - self.base;
        if let Ok(drop_frames) = usize::try_from(keep_from)
            && drop_frames > 0
        {
            let drop_samples = (drop_frames * CHANNELS).min(self.history.len());
            self.history.drain(..drop_samples);
            self.base += to_i64(drop_samples / CHANNELS);
        }
        &self.out
    }
}

/// One output frame: `kernel` against `window`, as many interleaved stereo frames as it has taps
/// (module doc, Cost). Each channel sums in four parts, tap `k` into part `k % 4`, so no add
/// waits on the one before it; a remainder of fewer than four taps sums on its own.
fn convolve(kernel: &[f32], window: &[f32]) -> [f32; CHANNELS] {
    let (quads, rest) = kernel.as_chunks::<4>();
    let (frames, tail) = window.as_chunks::<{ 4 * CHANNELS }>();
    let mut parts = [0.0_f32; 4 * CHANNELS];
    for (&[c0, c1, c2, c3], frame) in quads.iter().zip(frames) {
        let taps = [c0, c0, c1, c1, c2, c2, c3, c3];
        for ((part, &sample), c) in parts.iter_mut().zip(frame).zip(taps) {
            *part += c * sample;
        }
    }
    let (mut left, mut right) = (0.0_f32, 0.0_f32);
    for (c, &[l, r]) in rest.iter().zip(tail.as_chunks::<CHANNELS>().0) {
        left += c * l;
        right += c * r;
    }
    let [l0, r0, l1, r1, l2, r2, l3, r3] = parts;
    [left + (l0 + l1) + (l2 + l3), right + (r0 + r1) + (r2 + r3)]
}

fn to_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// `phases` kernels of `2 * half` taps for a cutoff of `cutoff` cycles per input frame. Tap `k`
/// of phase `p` weighs input frame `i - half + 1 + k` for an output at input position
/// `i + p / phases`.
#[expect(clippy::cast_precision_loss, reason = "tap and phase counts are small")]
#[expect(clippy::cast_possible_truncation, reason = "coefficients are stored as f32")]
fn design(phases: u64, half: usize, cutoff: f64) -> Vec<f32> {
    let taps = 2 * half;
    let mut coeffs = Vec::with_capacity(usize::try_from(phases).unwrap_or(0) * taps);
    let i0_beta = bessel_i0(KAISER_BETA);
    for p in 0..phases {
        let frac = p as f64 / phases as f64;
        let start = coeffs.len();
        for k in 0..taps {
            let distance = (k as f64 - (half as f64 - 1.0)) - frac;
            let x = distance / half as f64;
            let window = if x.abs() >= 1.0 {
                0.0
            } else {
                bessel_i0(KAISER_BETA * (1.0 - x * x).sqrt()) / i0_beta
            };
            coeffs.push(2.0 * cutoff * sinc(2.0 * cutoff * distance) * window);
        }
        let sum: f64 = coeffs[start..].iter().sum();
        for c in &mut coeffs[start..] {
            *c /= sum;
        }
    }
    coeffs.into_iter().map(|c| c as f32).collect()
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

/// The modified Bessel function of the first kind, order 0, by its power series.
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-16 {
        let factor = x / (2.0 * k);
        term *= factor * factor;
        sum += term;
        k += 1.0;
    }
    sum
}

#[cfg(test)]
#[path = "resample_measure_tests.rs"]
mod measure_tests;
#[cfg(test)]
#[path = "resample_tests.rs"]
mod tests;
