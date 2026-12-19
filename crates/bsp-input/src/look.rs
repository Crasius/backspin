//! How the look values become a picture: the fixed parts of the drawing and the functions every
//! side shares. The values themselves and their presets are the sidecar's
//! (`bsp_model::clip::overlay`), re-exported here; [`Look`] is the mouse pad's.
//!
//! - **Seekable.** Everything is a function of the track and the time drawn, never of when a
//!   frame was drawn before: a trail point fades by its own age ([`fade`]), a click ring by the
//!   time since its press ([`RING_MS`]), a cap by the time since its key changed ([`press`]).
//!   So a seek, a scrub, a frame step, reverse play and the export show the same picture for the
//!   same frame.
//! - **A bounded past.** No model reads further back than [`HISTORY_MS`] before the time it
//!   draws. That is the lead a clip's track holds before its first frame and the lead a cut
//!   keeps, so the first frame of a clip and of a cut already has its whole past.
//! - **Sensitivity.** Counts per pad width: the user's value, or one value per clip that makes
//!   the 95th percentile of the movement within any 250 ms fill 40 % of the pad
//!   ([`AutoCounts`]), computed once when the clip opens.
//! - **Fixed values**, ours: the dark edge under a line without a plate, the head dot, the click
//!   ring, the dot grid, and the ramp of a press ([`RAMP_MS`]). The colours are the look's.
//! - **Faces.** The cap labels are drawn in the look's face ([`KeyFont`]) at one of two weights
//!   ([`label_weight`]). Inter ships with the app; Bahnschrift and Segoe UI are Windows' own and
//!   are read from the system's font folder by the name [`font_file`] gives, never shipped.

pub use bsp_model::clip::overlay::{
    Backdrop, CapLook, DepthShows, KeyFont, KeysBackdrop, KeysLook, KeysPreset, MouseLook as Look,
    MousePreset, Rgb, Rgba, Sensitivity, SpeedShows, TrailMode,
};

use crate::sample::MouseSample;
use crate::track::step;

/// How far back from the time drawn a model reads (module doc, A bounded past).
pub const HISTORY_MS: u32 = crate::file::LEAD_MS;
/// How long a click's ring grows and fades.
pub const RING_MS: u32 = 300;
/// A cap reaches its pressed look this long after the press and leaves it over as long after
/// the release, in a straight line (60 ms, linear). It moves nothing: it is the ramp of
/// the fill, the outline and the colours of a key without live depth.
pub const RAMP_MS: u16 = 60;
/// A press shows for at least this long, so a tap shorter than a video frame is still seen.
pub const MIN_PRESS_MS: u16 = 50;
/// A cap's change older than this is settled: every ramp is long over. Times since a
/// change saturate here, which is what makes a cap's state independent of how far back the
/// loaded span reaches.
pub const SETTLED_MS: u16 = 1000;
/// The opacity of the dark edge under the line, in 255ths: 35 %.
pub const EDGE_ALPHA: u8 = 89;

/// The opacity of the grid's dots: 22 %.
pub const GRID_ALPHA: u8 = 56;
/// The dot grid's spacing in pad widths.
pub const GRID_STEP: f32 = 0.125;
/// The speed, in pad widths per second, at which the line is at its thinnest or at its fast
/// colour.
pub const FULL_SPEED: f32 = 4.0;

/// The window the automatic sensitivity measures movement in.
const AUTO_WINDOW_MS: u32 = 250;
/// The sensitivity of a track without movement.
const DEFAULT_COUNTS: u32 = 2000;

/// Smooth start and stop over `0..=1`.
pub fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The opacity of a trail point whose age is `age` of the trail's length (`0..=1`).
pub fn fade(age: f32) -> f32 {
    ease(1.0 - age)
}

/// How pressed a cap looks, `0..=1`: `since_down_ms` and `since_up_ms` are the times since its
/// last press and release (saturated at [`SETTLED_MS`]), `ramp_ms` the ramp's length
/// ([`RAMP_MS`]; the editor passes 0 under reduced motion, which is a step).
pub fn press(down: bool, since_down_ms: u16, since_up_ms: u16, ramp_ms: u16) -> f32 {
    let ramp = f32::from(ramp_ms);
    let along = |ms: f32| if ramp <= 0.0 { 1.0 } else { (ms / ramp).clamp(0.0, 1.0) };
    let since_down = f32::from(since_down_ms);
    if down {
        return along(since_down);
    }
    // The release shows from the real release, or from the least time a press shows.
    let shown = f32::from(since_down_ms.saturating_sub(since_up_ms).max(MIN_PRESS_MS));
    let released = since_down - shown;
    if released < 0.0 {
        return along(since_down);
    }
    along(shown) * (1.0 - along(released))
}

/// The weight the cap labels are drawn at, as a value of a face's weight axis.
pub const fn label_weight(bold: bool) -> u16 {
    if bold { 700 } else { 500 }
}

/// The file of `font` in the system's font folder; `None` for Inter, which ships with the app.
/// Bahnschrift is one variable file; Segoe UI has no weight of 500, so its regular file stands
/// for it.
pub const fn font_file(font: KeyFont, bold: bool) -> Option<&'static str> {
    match (font, bold) {
        (KeyFont::Inter, _) => None,
        (KeyFont::Bahnschrift, _) => Some("bahnschrift.ttf"),
        (KeyFont::SegoeUi, false) => Some("segoeui.ttf"),
        (KeyFont::SegoeUi, true) => Some("segoeuib.ttf"),
    }
}

/// The counts that cross the pad once under `look`, given the clip's automatic sensitivity.
pub fn counts_per_pad(look: &Look, auto_counts: u32) -> f64 {
    let counts = match look.sensitivity {
        Sensitivity::Auto => auto_counts,
        Sensitivity::CountsPerPad(counts) => counts,
    };
    f64::from(counts.clamp(Look::COUNTS_PER_PAD.0, Look::COUNTS_PER_PAD.1))
}

/// The automatic sensitivity of a track (module doc, Sensitivity): push every mouse sample in
/// time order, then [`AutoCounts::finish`].
#[derive(Clone, Debug, Default)]
pub struct AutoCounts {
    window: u32,
    sum: [i64; 2],
    /// The movement of each window that had any, as the larger of its two axes.
    moves: Vec<u32>,
}

impl AutoCounts {
    pub fn push(&mut self, sample: &MouseSample) {
        let window = sample.t_ms / AUTO_WINDOW_MS;
        if window != self.window {
            self.close();
            self.window = window;
        }
        self.sum = step(self.sum, sample);
    }

    fn close(&mut self) {
        let [x, y] = std::mem::take(&mut self.sum);
        let moved = x.unsigned_abs().max(y.unsigned_abs());
        if moved > 0 {
            self.moves.push(u32::try_from(moved).unwrap_or(u32::MAX));
        }
    }

    /// The counts per pad at which the 95th percentile of the windows' movement fills 40 % of
    /// the pad; a default for a track without movement.
    pub fn finish(mut self) -> u32 {
        self.close();
        if self.moves.is_empty() {
            return DEFAULT_COUNTS;
        }
        let rank = (self.moves.len() * 95).div_ceil(100).max(1) - 1;
        let (_, typical, _) = self.moves.select_nth_unstable(rank);
        let counts = u64::from(*typical) * 5 / 2;
        let (least, most) = Look::COUNTS_PER_PAD;
        u32::try_from(counts).unwrap_or(most).clamp(least, most)
    }
}

/// The automatic sensitivity of a track that is in memory whole.
pub fn auto_counts(mouse: &[MouseSample]) -> u32 {
    let mut auto = AutoCounts::default();
    for sample in mouse {
        auto.push(sample);
    }
    auto.finish()
}

/// A colour between `from` and `to`, with `alpha` of `0..=1` over it, as straight RGBA.
pub(crate) fn mix(from: Rgb, to: Rgb, t: f32, alpha: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    let channel =
        |a: u8, b: u8| unit_to_byte((f32::from(a) + (f32::from(b) - f32::from(a)) * t) / 255.0);
    [channel(from.0, to.0), channel(from.1, to.1), channel(from.2, to.2), unit_to_byte(alpha)]
}

/// A colour between `from` and `to` with their own alphas, times `alpha`, as straight RGBA.
pub(crate) fn mix_rgba(from: Rgba, to: Rgba, t: f32, alpha: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t) / 255.0;
    [
        unit_to_byte(channel(from.0, to.0)),
        unit_to_byte(channel(from.1, to.1)),
        unit_to_byte(channel(from.2, to.2)),
        unit_to_byte(channel(from.3, to.3) * alpha),
    ]
}

/// `0..=1` as a byte.
pub(crate) fn unit_to_byte(unit: f32) -> u8 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 before the cast"
    )]
    let byte = (unit.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::Buttons;

    fn moved(t_ms: u32, dx: i16) -> MouseSample {
        MouseSample { t_ms, dx, dy: 0, buttons: Buttons::NONE, wheel: 0 }
    }

    #[test]
    fn the_automatic_sensitivity_lets_a_typical_fast_move_fill_two_fifths_of_the_pad() {
        // Twenty windows that move 100 to 2000 counts: the 95th percentile is the 19th, 1900.
        let samples: Vec<MouseSample> = (0..20u32)
            .map(|w| moved(w * 250 + 10, i16::try_from((w + 1) * 100).unwrap()))
            .collect();
        assert_eq!(auto_counts(&samples), 1900 * 5 / 2);
        // Movement that cancels inside one window counts as none; rest counts as none.
        assert_eq!(auto_counts(&[moved(10, 500), moved(20, -500)]), 2000, "the default");
        assert_eq!(auto_counts(&[]), 2000);
        assert_eq!(auto_counts(&[moved(0, 1)]), Look::COUNTS_PER_PAD.0, "clamped");
    }

    #[test]
    fn a_press_ramps_in_a_straight_line_shows_its_shortest_time_and_ramps_back() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert!(near(press(true, 0, SETTLED_MS, RAMP_MS), 0.0));
        assert!(near(press(true, 30, SETTLED_MS, RAMP_MS), 0.5), "linear");
        assert!(near(press(true, 60, SETTLED_MS, RAMP_MS), 1.0));
        assert!(near(press(true, 0, SETTLED_MS, 0), 1.0), "0 is a step");
        // A tap of 10 ms still rises for the least time a press shows, 50 ms, then ramps back.
        assert!(near(press(false, 45, 35, RAMP_MS), 0.75));
        assert!(near(press(false, 80, 70, RAMP_MS), 50.0 / 60.0 * 0.5));
        assert!(near(press(false, 110, 100, RAMP_MS), 0.0));
        // A long hold released 30 ms ago is half way back.
        assert!(near(press(false, SETTLED_MS, 30, RAMP_MS), 0.5));
        assert!(near(press(false, SETTLED_MS, SETTLED_MS, RAMP_MS), 0.0), "settled");
        assert!(near(press(false, 300, 290, 0), 0.0), "a step both ways");
    }
}
