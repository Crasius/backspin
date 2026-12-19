//! The tone map from an HDR capture to SDR, one HLSL source (`shaders/tone_map.hlsl`)
//! that every pass reading a capture texture prepends to its own: the conversion, the region pass
//! and the thumbnails. So the clip, the detector and the black-capture check see the same SDR
//! picture of an HDR game.
//!
//! - **When.** A capture texture of [`CaptureFormat::Rgba16Float`] (`bsp-capture` picks it on an
//!   HDR display) carries the display's SDR white level and peak; each pass puts [`constants`] of
//!   its format and the engine's [`ToneState`] into its constant buffer, and the shader maps every
//!   texel. A BGRA8 texture gets zeros there, and the shaders read its texels as before: one
//!   branch on a constant, no other change. A pass's constants change only with its source's
//!   format or the state, so only while the engine eases from one state to the other.
//! - **Scale.** scRGB is linear with 1.0 at 80 nits and BT.709 primaries; Windows composes SDR
//!   content at the SDR white level, so that level is the SDR clip's white, and the desktop and
//!   an SDR game look as they do on an SDR display.
//! - **Out of gamut.** A wide-gamut colour has negative scRGB channels. It moves towards the grey
//!   of its own luminance (BT.709 weights) until its lowest channel is 0: the luminance stays and
//!   the hue stays, where clipping each channel would shift both.
//! - **Curve.** ITU-R BT.2390's EETF in the PQ domain, from the source range (0 to the source's
//!   peak) to the target range (0 to the SDR white): the identity below its knee
//!   `KS = 1.5 * maxLum - 0.5`, a Hermite spline above it that reaches the white at the peak with
//!   a slope of zero, so highlights roll off instead of clipping, and everything up to the knee
//!   keeps its exact level. It is applied to the brightest channel and the others scaled by the
//!   same factor, so the ratios between the channels, and with them the hue, stay. Why this
//!   curve: it is the broadcast standard for the same problem (HDR content on a less bright
//!   display), works in PQ, which is close to how the eye spaces brightness, and needs no
//!   parameter beyond the two levels Windows reports. Extended Reinhard was the other candidate:
//!   it compresses from the black up, so it would have darkened every SDR-range tone, where
//!   BT.2390 leaves all below the knee as it is. Its source range ends at the content's peak
//!   (Peak and state).
//! - **Monotonic.** BT.2390's spline rises everywhere only while `maxLum`, the white's PQ code
//!   over the peak's, is at least 1/3: below it the knee clamps to 0 and the spline overshoots
//!   the white and falls back. The white is taken as at least 80 nits, the scRGB reference white
//!   and the lowest SDR white level Windows' slider offers \[untested\], and PQ stops at 10,000
//!   nits, so `maxLum` is at least PQ(80) / PQ(10,000) = 0.486 in either state.
//! - **Peak and state** (the latch). BT.2390's source peak is the content's peak, and
//!   [`ToneState`] says which content the engine has seen. In the SDR state the source's peak is
//!   the SDR white: `maxLum` is 1 and the knee 1, so the map is the identity up to the white and a
//!   clip above it, and SDR content (an SDR game, the desktop) lands exactly where Windows' own
//!   BGRA8 capture puts it (white at luma 235). In the HDR state it is the display's peak
//!   (`DXGI_OUTPUT_DESC1::MaxLuminance`, at least the white): a game that renders brighter than
//!   its display can show is clipped at that peak, as the display does, and the white itself lies
//!   above the knee, so it lands a little below SDR's 1.0 (at a 200-nit white on a 1000-nit display
//!   78 % linear, luma 212; the test `the_hdr_state_rolls_off_from_below_the_white`). Between the
//!   two, while the engine eases from one to the other, the source peak's PQ code moves linearly
//!   from the white's to the display peak's. A display no brighter than its white gets the clip in
//!   both states.
//! - **Encoding.** The result is linear SDR; the sRGB transfer function makes it the
//!   gamma-encoded values a BGRA8 capture holds, so the BT.709 matrix, the region rules and the
//!   thumbnail levels after it stay those of SDR.
//! - **Broken texels.** A NaN or infinite FP16 channel counts as 0 wherever texels are summed
//!   before the map (the conversion's taps, the thumbnails' blocks; `finite_rgb`), so one cannot
//!   make its footprint's mean NaN and the block black. Negative channels stay: the out-of-gamut
//!   step needs them, and a clip per channel there would shift the hue.
//! - **Cost.** No pass of its own: each pass maps the texels it reads. The conversion maps each
//!   output pixel once, after its scaling taps (averaged in linear light); the region pass maps
//!   each texel it sums, the thumbnails each block's linear mean.

use bsp_model::units::{CaptureFormat, HdrLevels};

/// The shared HLSL source (module doc).
pub(crate) const SOURCE: &str = include_str!("shaders/tone_map.hlsl");

/// The 32-bit words of the `tone` vector in each pass's constant buffer.
pub(crate) const WORDS: usize = 4;

/// Which content an HDR capture's tone map is set for (module doc, Peak and state): the source's
/// peak from the SDR white ([`ToneState::SDR`]) to the display's peak ([`ToneState::HDR`]), or a
/// point between the two while the engine eases from one to the other. A BGRA8 capture ignores
/// it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ToneState {
    /// The way from the SDR state (0) to the HDR state (1), in the PQ domain.
    progress: f32,
}

impl ToneState {
    /// SDR content: the source's peak is the SDR white, the map the identity up to it and a clip.
    pub const SDR: Self = Self { progress: 0.0 };
    /// HDR content: the source's peak is the display's, BT.2390's roll-off.
    pub const HDR: Self = Self { progress: 1.0 };

    /// The state `progress` of the way from SDR to HDR, within 0 to 1; NaN is SDR.
    pub fn between(progress: f32) -> Self {
        let progress = if progress.is_nan() { 0.0 } else { progress.clamp(0.0, 1.0) };
        Self { progress }
    }
}

/// The `tone` vector of `tone_map.hlsl` for a capture texture of `format` in `state`: zeros for
/// BGRA8.
pub(crate) fn constants(format: CaptureFormat, state: ToneState) -> [u32; WORDS] {
    match format {
        CaptureFormat::Bgra8 => [0; WORDS],
        CaptureFormat::Rgba16Float(levels) => {
            let curve = Curve::new(levels, state);
            #[expect(clippy::cast_possible_truncation, reason = "f32 for the shader")]
            let words = [curve.white, curve.peak_code, curve.max_lum, curve.knee]
                .map(|value| (value as f32).to_bits());
            words
        }
    }
}

/// BT.2390's parameters for one display in one state (module doc, Curve, Peak and state).
#[derive(Clone, Copy, Debug)]
struct Curve {
    /// The SDR white in nits.
    white: f64,
    /// The PQ code of the source's peak.
    peak_code: f64,
    /// The PQ code of the white over `peak_code`.
    max_lum: f64,
    /// The knee `KS`, within 0 to 1.
    knee: f64,
}

/// The scRGB reference white in nits, the least white the curve takes (module doc, Monotonic).
const LEAST_WHITE_NITS: u16 = 80;

impl Curve {
    fn new(levels: HdrLevels, state: ToneState) -> Self {
        let white = f64::from(levels.sdr_white_nits.max(LEAST_WHITE_NITS));
        let display = f64::from(levels.peak_nits).max(white);
        let white_code = pq_from_nits(white);
        // PQ(source peak) = lerp(PQ(white), PQ(display peak), progress).
        let progress = f64::from(state.progress);
        let peak_code = white_code + (pq_from_nits(display) - white_code) * progress;
        let max_lum = white_code / peak_code;
        Self { white, peak_code, max_lum, knee: (1.5 * max_lum - 0.5).clamp(0.0, 1.0) }
    }
}

/// SMPTE ST 2084's inverse EOTF: nits to the PQ code.
fn pq_from_nits(nits: f64) -> f64 {
    const M1: f64 = 0.159_301_757_812_5;
    const M2: f64 = 78.843_75;
    const C1: f64 = 0.835_937_5;
    const C2: f64 = 18.851_562_5;
    const C3: f64 = 18.687_5;
    let y = (nits / 10_000.0).clamp(0.0, 1.0).powf(M1);
    ((C1 + C2 * y) / (1.0 + C3 * y)).powf(M2)
}

/// The shader's map on the CPU, for the GPU tests' expected codes.
#[cfg(test)]
pub(crate) fn sdr_from_scrgb(scrgb: [f64; 3], levels: HdrLevels, state: ToneState) -> [f64; 3] {
    const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];
    fn nits_from_pq(code: f64) -> f64 {
        const M1: f64 = 0.159_301_757_812_5;
        const M2: f64 = 78.843_75;
        const C1: f64 = 0.835_937_5;
        const C2: f64 = 18.851_562_5;
        const C3: f64 = 18.687_5;
        let p = code.clamp(0.0, 1.0).powf(1.0 / M2);
        10_000.0 * ((p - C1).max(0.0) / (C2 - C3 * p)).powf(1.0 / M1)
    }
    let curve = Curve::new(levels, state);
    let mut nits = scrgb.map(|v| v * 80.0);
    let luminance: f64 = nits.iter().zip(LUMA).map(|(v, w)| v * w).sum();
    if luminance <= 0.0 {
        return [0.0; 3];
    }
    let lowest = nits.iter().copied().fold(f64::INFINITY, f64::min);
    if lowest < 0.0 {
        nits = nits.map(|v| luminance + (v - luminance) * (luminance / (luminance - lowest)));
    }
    let highest = nits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let code = (pq_from_nits(highest) / curve.peak_code).min(1.0);
    let mapped = if code > curve.knee {
        let t = (code - curve.knee) / (1.0 - curve.knee);
        let (t2, t3) = (t * t, t * t * t);
        let eased = (2.0 * t3 - 3.0 * t2 + 1.0) * curve.knee
            + (t3 - 2.0 * t2 + t) * (1.0 - curve.knee)
            + (-2.0 * t3 + 3.0 * t2) * curve.max_lum;
        nits_from_pq(eased * curve.peak_code)
    } else {
        highest
    };
    let scale = (mapped / curve.white).min(1.0) / highest;
    nits.map(|v| {
        let linear = (v * scale).clamp(0.0, 1.0);
        if linear <= 0.003_130_8 { linear * 12.92 } else { 1.055 * linear.powf(1.0 / 2.4) - 0.055 }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVELS: HdrLevels = HdrLevels { sdr_white_nits: 200, peak_nits: 1000 };

    /// Grey at `times` the SDR white, as scRGB.
    fn grey(times: f64) -> [f64; 3] {
        [times * 200.0 / 80.0; 3]
    }

    /// The limited-range luma code of an sRGB grey level.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a code")]
    fn luma(level: f64) -> u8 {
        (16.0 + 219.0 * level).round() as u8
    }

    /// The luma code of a grey of `nits` on `levels` in `state`.
    fn luma_of_nits(nits: f64, levels: HdrLevels, state: ToneState) -> u8 {
        luma(sdr_from_scrgb([nits / 80.0; 3], levels, state)[0])
    }

    #[test]
    fn the_hdr_state_keeps_the_tones_below_its_knee_and_rolls_the_highlights_off_below_white() {
        // A dim grey lies below the knee: exactly the SDR level of its light.
        let dim = sdr_from_scrgb(grey(0.2), LEVELS, ToneState::HDR);
        let want = 1.055 * 0.2_f64.powf(1.0 / 2.4) - 0.055;
        assert!((dim[0] - want).abs() < 1e-9, "{dim:?} against {want}");
        // From the white to the peak and past it: rising, below 1.0 until the peak, never above.
        let levels: Vec<f64> = [0.5, 1.0, 2.0, 3.0, 4.0, 4.99, 5.0, 10.0]
            .map(|t| sdr_from_scrgb(grey(t), LEVELS, ToneState::HDR)[0])
            .into();
        assert!(levels.windows(2).all(|pair| pair[0] <= pair[1]), "monotonic: {levels:?}");
        assert!(levels[..5].iter().all(|&v| v < 1.0), "rolled off below the peak: {levels:?}");
        assert!((levels[6] - 1.0).abs() < 1e-9 && (levels[7] - 1.0).abs() < 1e-9, "{levels:?}");
    }

    /// The module doc's numbers (Peak and state) on a 200-nit white and a 1000-nit display: the
    /// SDR state is the identity up to the white (luma 235 there, as Windows' BGRA8 capture) and a
    /// clip above; the HDR state rolls off from below the white, which lands at 212.
    #[test]
    fn the_hdr_state_rolls_off_from_below_the_white() {
        let table: [(f64, u8, u8); 11] = [
            (0.0, 16, 16),
            (20.0, 92, 92),
            (50.0, 134, 134),
            (100.0, 177, 176),
            (150.0, 209, 200),
            (200.0, 235, 212),
            (300.0, 235, 225),
            (400.0, 235, 231),
            (600.0, 235, 234),
            (1000.0, 235, 235),
            (2000.0, 235, 235),
        ];
        for (nits, sdr, hdr) in table {
            assert_eq!(luma_of_nits(nits, LEVELS, ToneState::SDR), sdr, "SDR state, {nits} nits");
            assert_eq!(luma_of_nits(nits, LEVELS, ToneState::HDR), hdr, "HDR state, {nits} nits");
        }
        // The HDR state's white on other displays.
        for (white, peak, want) in
            [(240, 1000, 215), (80, 1000, 199), (480, 600, 232), (200, 1500, 207)]
        {
            let levels = HdrLevels { sdr_white_nits: white, peak_nits: peak };
            let got = luma_of_nits(f64::from(white), levels, ToneState::HDR);
            assert_eq!(got, want, "{levels:?}");
        }
    }

    /// The ease (module doc, Peak and state): halfway from SDR to HDR the curve still rises, and
    /// every tone lies between its two states.
    #[test]
    fn a_state_between_lies_between_the_two_states_and_rises() {
        let half = ToneState::between(0.5);
        let mapped: Vec<f64> = (0..=800)
            .map(|step| sdr_from_scrgb(grey(f64::from(step) / 100.0), LEVELS, half)[0])
            .collect();
        assert!(mapped.windows(2).all(|pair| pair[0] <= pair[1] + 1e-12), "{mapped:?}");
        for step in 0..=800 {
            let scrgb = grey(f64::from(step) / 100.0);
            let [sdr, hdr] =
                [ToneState::SDR, ToneState::HDR].map(|s| sdr_from_scrgb(scrgb, LEVELS, s)[0]);
            let between = sdr_from_scrgb(scrgb, LEVELS, half)[0];
            assert!(
                hdr - 1e-12 <= between && between <= sdr + 1e-12,
                "{step}: {hdr} {between} {sdr}"
            );
        }
        // The white's code moves strictly from 235 towards 212.
        assert_eq!(luma(sdr_from_scrgb(grey(1.0), LEVELS, half)[0]), 223);
        assert_eq!(ToneState::between(f32::NAN), ToneState::SDR);
        assert_eq!(ToneState::between(2.0), ToneState::HDR);
    }

    /// Regression: a white below 80 nits put `maxLum` under 1/3, where the spline overshoots the
    /// white and falls back (module doc, Monotonic).
    #[test]
    fn the_curve_rises_everywhere_for_any_white_and_peak_windows_reports() {
        for (white, peak) in [(1, 10_000), (40, 10_000), (80, u16::MAX), (80, 1000), (480, 600)] {
            let levels = HdrLevels { sdr_white_nits: white, peak_nits: peak };
            for state in [ToneState::SDR, ToneState::between(0.3), ToneState::HDR] {
                assert!(Curve::new(levels, state).max_lum >= 1.0 / 3.0, "{levels:?}");
                let mapped: Vec<f64> = (1..=400)
                    .map(|step| sdr_from_scrgb([f64::from(step) * 0.5; 3], levels, state)[0])
                    .collect();
                let rising = mapped.windows(2).all(|pair| pair[0] <= pair[1] + 1e-12);
                assert!(rising, "{levels:?} {state:?}: {mapped:?}");
            }
        }
    }

    #[test]
    fn a_display_no_brighter_than_its_white_clips_at_the_white_and_keeps_the_hue() {
        let flat = HdrLevels { sdr_white_nits: 200, peak_nits: 200 };
        for state in [ToneState::SDR, ToneState::HDR] {
            let white = sdr_from_scrgb(grey(1.0), flat, state);
            assert!(white.iter().all(|v| (v - 1.0).abs() < 1e-9), "{white:?}");
            // Twice the white in orange: the brightest channel stops at 1.0, the others scale.
            let orange = sdr_from_scrgb([5.0, 2.5, 0.0], flat, state);
            let half = 1.055 * 0.5_f64.powf(1.0 / 2.4) - 0.055;
            let kept = (orange[0] - 1.0).abs() < 1e-9 && (orange[1] - half).abs() < 1e-9;
            assert!(kept, "{orange:?}");
        }
        // The two states are one curve there (module doc, Peak and state).
        assert_eq!(
            constants(CaptureFormat::Rgba16Float(flat), ToneState::SDR),
            constants(CaptureFormat::Rgba16Float(flat), ToneState::HDR)
        );
    }

    #[test]
    fn a_colour_outside_bt709_keeps_its_luminance_and_loses_its_negative_channel() {
        let flat = HdrLevels { sdr_white_nits: 80, peak_nits: 80 };
        // A saturated BT.2020 green in scRGB: red and blue negative.
        let green = [-0.3, 0.6, -0.05];
        let luminance = 0.2126 * -0.3 + 0.7152 * 0.6 + 0.0722 * -0.05;
        let mapped = sdr_from_scrgb(green, flat, ToneState::SDR);
        let linear =
            mapped.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        let kept = 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
        assert!((kept - luminance).abs() < 1e-9, "{kept} against {luminance}");
        assert!(linear.iter().all(|&v| v >= 0.0) && linear[1] > linear[0], "{linear:?}");
        assert!(linear[0].min(linear[2]).abs() < 1e-12, "the lowest channel is 0: {linear:?}");
    }
}
