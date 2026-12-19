//! Motion: the durations and curves every animation goes through, so reduced motion makes all of
//! them instant at once.
//!
//! Each helper is a thin layer over egui's `animate_bool_with_time_and_easing`: egui requests a
//! repaint only while a value is between its ends, so an animation costs frames only while it
//! moves and nothing once it settled (RS-PERF-03). Reduced motion (the system setting, which
//! whoever has the window reads and hands to `theme::install`) sets `Style::animation_time` to 0
//! through [`set_reduced`]; [`seconds`] then turns every duration into 0 and egui jumps to the end.
//!
//! Entering moves use [`ease_out`] at the full duration, leaving moves [`ease_in`] at
//! [`EXIT_SHARE`] of it. A move reversed half-way runs back from where it is.
//!
//! A looping animation (the skeleton sweep, the recording dot) is bounded in time and runs only
//! while motion is on and the window has the focus ([`Loop`], UR-03); behind another window it
//! rests, and minimized nothing is drawn at all ([`Presence`], UR-04).
//!
//! # The motion
//! [`FAST`] (120 ms) stands for the hover, since a hover fill that follows the pointer within
//! 150 ms reads as instant; [`REVEAL`] (220 ms) is the reveal, the editor's full view opening, and
//! [`EXIT_SHARE`] of it (152 ms) its fold. The recorder's dot breathes on a 2.4 s [`Loop`] while
//! the buffer or a recording runs.

use egui::{Context, Id, Theme, ViewportInfo};

use crate::narrow;

/// Hover and press fills, a caption button: 120 ms.
pub const FAST: f32 = 0.12;
/// Toggles, a tab's underline, a row's height hand-off: 180 ms.
pub const MEDIUM: f32 = 0.18;
/// Menus and popups opening, toasts arriving: 220 ms.
pub const REVEAL: f32 = 0.22;
/// A panel or the full player opening: 280 ms.
pub const SLOW: f32 = 0.28;
/// Leaving takes this share of entering.
pub const EXIT_SHARE: f32 = 0.69;
/// egui's own transitions (collapsing headers, scroll glides) while motion is on.
pub const EGUI_ANIMATION_SECONDS: f32 = FAST;

/// The duration to animate `duration` with: 0 under reduced motion.
pub fn seconds(ctx: &Context, duration: f32) -> f32 {
    if ctx.global_style().animation_time > 0.0 { duration } else { 0.0 }
}

/// Whether motion is on (the system's reduced-motion setting is off).
pub fn is_on(ctx: &Context) -> bool {
    seconds(ctx, 1.0) > 0.0
}

/// Reduced motion on or off: every helper here, and egui's own animations, become instant or run
/// again. Applies to both palettes' styles. Only a change asks for a frame: a caller that hands
/// over the same setting every frame (an add-on view's runner takes it from every frame-in) would
/// otherwise never let its context rest.
pub fn set_reduced(ctx: &Context, reduced: bool) {
    let time = if reduced { 0.0 } else { EGUI_ANIMATION_SECONDS };
    let held = [Theme::Dark, Theme::Light].map(|theme| ctx.style_of(theme).animation_time);
    if held.iter().all(|held| (*held > 0.0) != reduced) {
        return;
    }
    ctx.all_styles_mut(|style| style.animation_time = time);
    ctx.request_repaint();
}

/// How much of the window the user sees, which decides what may ask for frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// In front with the focus: everything moves.
    Focused,
    /// On screen behind another window: only what changes by itself (a playing clip) asks for
    /// frames; loops rest.
    Unfocused,
    /// Minimized or occluded: nothing is drawn, nothing asks for a frame.
    Hidden,
}

impl Presence {
    /// The root window's presence this frame; what the system does not report counts as shown.
    pub fn of(ctx: &Context) -> Self {
        ctx.input(|input| Self::of_viewport(input.viewport()))
    }

    pub fn of_viewport(viewport: &ViewportInfo) -> Self {
        if viewport.visible() == Some(false) {
            Self::Hidden
        } else if viewport.focused == Some(false) {
            Self::Unfocused
        } else {
            Self::Focused
        }
    }
}

/// Whether a looping animation may run: motion is on and the window has the focus.
pub fn loops(ctx: &Context) -> bool {
    is_on(ctx) && Presence::of(ctx) == Presence::Focused
}

/// A surface's progress from hidden (0) to shown (1): towards `shown` in `duration` with
/// [`ease_out`], back in [`EXIT_SHARE`] of it with [`ease_in`].
pub fn progress(ctx: &Context, id: Id, shown: bool, duration: f32) -> f32 {
    let (time, easing): (f32, fn(f32) -> f32) =
        if shown { (duration, ease_out) } else { (duration * EXIT_SHARE, ease_in) };
    ctx.animate_bool_with_time_and_easing(id, shown, seconds(ctx, time), easing)
}

/// A colour or opacity change (hover, a hairline): `duration` both ways on [`soft`].
pub fn fade(ctx: &Context, id: Id, on: bool, duration: f32) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, on, seconds(ctx, duration), soft)
}

/// A value easing towards `target` over `duration` (a tab's underline position, a row height);
/// frames are asked for only while it moves.
pub fn glide(ctx: &Context, id: Id, target: f32, duration: f32) -> f32 {
    ctx.animate_value_with_time(id, target, seconds(ctx, duration))
}

/// Puts the animation `id` back at 0 without a frame, so it plays from its start when its
/// surface shows again.
pub fn hide(ctx: &Context, id: Id) {
    ctx.animate_bool_with_time(id, false, 0.0);
}

/// A bounded loop (UR-03): the phase in 0..1 of a `period`-second cycle that started when
/// `key` last changed under `id`, for at most `bound` seconds. `None` once the bound passed,
/// under reduced motion and while the window has no focus; then nothing asks for a frame and
/// the caller paints its still state. A changed `key` (new content started loading) starts the
/// bound again.
#[derive(Debug, Clone, Copy)]
pub struct Loop {
    pub period: f64,
    pub bound: f64,
}

impl Loop {
    /// The phase of this frame, asking for the next frame only while it runs.
    pub fn phase(self, ctx: &Context, id: Id, key: u64) -> Option<f32> {
        let now = ctx.input(|input| input.time);
        let started = ctx.data_mut(|data| {
            let (last_key, started) = data.get_temp_mut_or_insert_with(id, || (key, now));
            if *last_key != key {
                *last_key = key;
                *started = now;
            }
            *started
        });
        let age = now - started;
        if !loops(ctx) || age >= self.bound || self.period <= 0.0 {
            return None;
        }
        ctx.request_repaint();
        Some(narrow((age / self.period).rem_euclid(1.0)))
    }

    /// Forgets the loop under `id`: the next [`Self::phase`] starts its bound again, for a loop
    /// that stopped (a busy button done) and may start again with the same key.
    pub fn reset(ctx: &Context, id: Id) {
        ctx.data_mut(|data| data.remove::<(u64, f64)>(id));
    }
}

/// The entering curve, `cubic-bezier(0.16, 1, 0.3, 1)`: fast, then a long settle.
pub fn ease_out(t: f32) -> f32 {
    cubic_bezier((0.16, 1.0), (0.3, 1.0), t)
}

/// The leaving curve, `cubic-bezier(0.4, 0, 1, 1)`: a slow start that speeds away.
pub fn ease_in(t: f32) -> f32 {
    cubic_bezier((0.4, 0.0), (1.0, 1.0), t)
}

/// CSS `ease-in-out`, `cubic-bezier(0.42, 0, 0.58, 1)`: the skeleton's sweep.
pub fn ease_in_out(t: f32) -> f32 {
    cubic_bezier((0.42, 0.0), (0.58, 1.0), t)
}

/// CSS `ease-out`, `cubic-bezier(0, 0, 0.58, 1)`: fades and colour changes.
pub fn soft(t: f32) -> f32 {
    cubic_bezier((0.0, 0.0), (0.58, 1.0), t)
}

/// The CSS curve through (0,0), `p1`, `p2`, (1,1) at time `t`: x is monotonic for control
/// points inside the unit square, so a bisection finds the parameter whose x is `t`.
fn cubic_bezier((x1, y1): (f32, f32), (x2, y2): (f32, f32), t: f32) -> f32 {
    /// Bisection steps: 2^-20 is far below a physical pixel of any animated distance.
    const STEPS: usize = 20;
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let at = |a: f32, b: f32, s: f32| {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    };
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..STEPS {
        let middle = f32::midpoint(low, high);
        if at(x1, x2, middle) < t {
            low = middle;
        } else {
            high = middle;
        }
    }
    at(y1, y2, f32::midpoint(low, high))
}

#[cfg(test)]
mod tests {
    use egui::{Context, Id, RawInput, ViewportId, ViewportInfo};

    use super::{Loop, Presence, ease_in, ease_out, set_reduced, soft};

    #[test]
    fn the_presence_follows_the_window_state() {
        let window = |minimized, occluded, focused| ViewportInfo {
            minimized,
            occluded,
            focused,
            ..ViewportInfo::default()
        };
        let of = Presence::of_viewport;
        assert_eq!(of(&window(None, None, None)), Presence::Focused);
        assert_eq!(of(&window(Some(false), None, Some(false))), Presence::Unfocused);
        assert_eq!(of(&window(Some(true), None, Some(true))), Presence::Hidden);
        assert_eq!(of(&window(Some(false), Some(true), Some(false))), Presence::Hidden);
    }

    #[test]
    fn the_curves_match_their_css_definitions() {
        for curve in [ease_out, ease_in, soft] {
            assert_eq!(curve(0.0), 0.0);
            assert_eq!(curve(1.0), 1.0);
            let mut last = 0.0;
            for step in 1..=20_u8 {
                let value = curve(f32::from(step) / 20.0);
                assert!(value >= last, "monotonic");
                last = value;
            }
        }
        assert!((ease_out(0.5) - 0.97).abs() < 0.02, "{}", ease_out(0.5));
        assert!((ease_in(0.5) - 0.32).abs() < 0.02, "{}", ease_in(0.5));
        assert!((soft(0.5) - 0.69).abs() < 0.02, "{}", soft(0.5));
    }

    /// One frame at `time` with the window `focused`: the loop's phase and whether it asked for
    /// another frame.
    fn frame(ctx: &Context, time: f64, focused: bool, key: u64) -> (Option<f32>, bool) {
        let mut input = RawInput { time: Some(time), ..RawInput::default() };
        input.viewports.insert(
            ViewportId::ROOT,
            ViewportInfo { focused: Some(focused), ..ViewportInfo::default() },
        );
        let mut phase = None;
        let mut output = ctx.run_ui(input, |ui| {
            phase = Loop { period: 1.0, bound: 2.0 }.phase(ui.ctx(), Id::unique("sweep"), key);
        });
        output.textures_delta.clear();
        let asked =
            output.viewport_output.values().any(|viewport| viewport.repaint_delay.is_zero());
        (phase, asked)
    }

    #[test]
    fn a_loop_runs_for_its_bound_while_focused_and_rests_otherwise() {
        let ctx = Context::default();
        set_reduced(&ctx, false);
        let (phase, asked) = frame(&ctx, 0.0, true, 1);
        assert_eq!(phase, Some(0.0));
        assert!(asked, "a running loop asks for the next frame");
        let (phase, _) = frame(&ctx, 1.25, true, 1);
        assert!((phase.unwrap_or_default() - 0.25).abs() < 1e-4, "{phase:?}");
        assert_eq!(frame(&ctx, 1.5, false, 1).0, None, "unfocused, the loop rests");
        assert_eq!(frame(&ctx, 2.5, true, 1), (None, false), "past its bound it stays still");
        assert_eq!(frame(&ctx, 2.6, true, 2).0, Some(0.0), "new content starts it again");
        set_reduced(&ctx, true);
        assert_eq!(frame(&ctx, 2.7, true, 3).0, None, "reduced motion keeps it still");
    }

    /// Whether a frame of `ctx` after `set_reduced(reduced)` asked for the next one at once.
    fn asks_after(ctx: &Context, reduced: bool) -> bool {
        set_reduced(ctx, reduced);
        let mut output = ctx.run_ui(RawInput::default(), |_| {});
        output.textures_delta.clear();
        output.viewport_output.values().any(|viewport| viewport.repaint_delay.is_zero())
    }

    /// Regression: an add-on view's runner hands the setting over every pass, and each call asked
    /// for a repaint, so the view asked for a frame in every frame. Only a change asks for one.
    #[test]
    fn only_a_change_of_reduced_motion_asks_for_a_frame() {
        let ctx = Context::default();
        // A new context's first passes ask for more passes of their own (its fonts).
        for _ in 0..3 {
            ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
        }
        assert!(asks_after(&ctx, true), "a change");
        for _ in 0..3 {
            assert!(!asks_after(&ctx, true), "the same setting again");
        }
        assert!(asks_after(&ctx, false), "a change back");
        assert!(!asks_after(&ctx, false), "and the same again");
    }
}
