//! Heights that settle instead of jumping (UL-04). When a block changes height because of a
//! hand-off (a rename field turning into the renamed title, a loading list turning into its rows),
//! the space it takes eases from the old height to the new one over [`DURATION`], so whatever sits
//! below slides instead of jumping. Every other change (typing, a window resize) is taken at once,
//! and so is every change under reduced motion.

use egui::{Context, Id, Rect, Ui, UiBuilder, vec2};
use ui_theme::theme::motion;

/// How long a height takes to settle.
pub const DURATION: f32 = motion::MEDIUM;

/// One block's height and the ease it is in, if any.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tween {
    /// The height the content has now.
    target: f32,
    /// The height the ease started from, and when.
    from: f32,
    start: f64,
}

impl Tween {
    /// A block whose content is `height` tall, shown at that height.
    pub fn at(height: f32) -> Self {
        Self { target: height, from: height, start: f64::NEG_INFINITY }
    }

    /// The height to give the block at `now`.
    pub fn shown(&self, now: f64, duration: f32) -> f32 {
        let t = progress(now - self.start, duration);
        if t >= 1.0 {
            return self.target;
        }
        self.from + (self.target - self.from) * motion::ease_out(t)
    }

    /// Still easing at `now`.
    pub fn is_moving(&self, now: f64, duration: f32) -> bool {
        (self.target - self.from).abs() > 0.5 && progress(now - self.start, duration) < 1.0
    }

    /// The content is `height` tall from `now` on: with `animate` the block eases there from the
    /// height it is shown at, else it takes it at once. True when an ease started.
    pub fn retarget(&mut self, height: f32, animate: bool, now: f64, duration: f32) -> bool {
        if (height - self.target).abs() <= 0.5 {
            return false;
        }
        let shown = self.shown(now, duration);
        let eases = animate && duration > 0.0 && (height - shown).abs() > 0.5;
        *self =
            if eases { Self { target: height, from: shown, start: now } } else { Self::at(height) };
        eases
    }
}

/// The share of `duration` that `elapsed` seconds cover; 1 for no duration.
#[expect(clippy::cast_possible_truncation, reason = "a share of a sub-second duration")]
fn progress(elapsed: f64, duration: f32) -> f32 {
    if duration <= 0.0 {
        return 1.0;
    }
    (elapsed / f64::from(duration)).clamp(0.0, 1.0) as f32
}

/// The duration of a settle in this context: zero under reduced motion.
pub fn duration(ctx: &Context) -> f32 {
    motion::seconds(ctx, DURATION)
}

/// Lays `content` out at its own height in the full width of `ui` and takes up the settled
/// height for it: a change while `animate` is true eases, any other change is taken at once.
/// While it eases the content is clipped to the settled height.
pub fn height<R>(ui: &mut Ui, id: Id, animate: bool, content: impl FnOnce(&mut Ui) -> R) -> R {
    let ctx = ui.ctx().clone();
    let now = ctx.input(|input| input.time);
    let duration = duration(&ctx);
    let state_id = id.with("settle");
    let before: Option<Tween> = ctx.data(|data| data.get_temp(state_id));
    let top_left = ui.cursor().min;
    let width = ui.available_width();
    let area = Rect::from_min_size(top_left, vec2(width, f32::INFINITY));
    let mut child = ui.new_child(UiBuilder::new().id_salt(id).max_rect(area).layout(*ui.layout()));
    let clipped = before
        .filter(|tween| tween.is_moving(now, duration))
        .map(|tween| tween.shown(now, duration));
    if let Some(shown) = clipped {
        let visible = Rect::from_min_size(top_left, vec2(width, shown));
        child.set_clip_rect(child.clip_rect().intersect(visible));
    }
    let inner = content(&mut child);
    let measured = child.min_rect().height();
    let mut tween = before.unwrap_or_else(|| Tween::at(measured));
    let started = tween.retarget(measured, animate, now, duration);
    let shown = tween.shown(now, duration);
    if tween.is_moving(now, duration) {
        ctx.request_repaint();
    }
    // An ease that starts this pass was painted unclipped: the next pass clips it.
    let can_discard =
        ctx.current_pass_index() + 1 < ctx.options(|options| options.max_passes.get());
    if started && clipped.is_none() && can_discard {
        ctx.request_discard("a settling height started to ease");
    }
    ctx.data_mut(|data| data.insert_temp(state_id, tween));
    let taken = Rect::from_min_size(top_left, vec2(child.min_rect().width().max(0.0), shown));
    ui.advance_cursor_after_rect(taken);
    inner
}

#[cfg(test)]
mod tests {
    use super::{DURATION, Tween};

    #[test]
    fn a_settle_eases_from_the_shown_height_and_lands_exactly() {
        let mut tween = Tween::at(200.0);
        assert!(tween.retarget(120.0, true, 10.0, DURATION), "a hand-off eases");
        assert!((tween.shown(10.0, DURATION) - 200.0).abs() < 0.01, "it starts where it was");
        let middle = tween.shown(10.0 + f64::from(DURATION) / 2.0, DURATION);
        assert!(middle < 200.0 && middle > 120.0, "halfway it is between: {middle}");
        let end = 10.0 + f64::from(DURATION);
        assert!((tween.shown(end, DURATION) - 120.0).abs() < 0.01, "it lands on the content");
        assert!(!tween.is_moving(end + 0.001, DURATION));
    }

    #[test]
    fn other_changes_and_reduced_motion_take_the_height_at_once() {
        let mut tween = Tween::at(200.0);
        assert!(!tween.retarget(240.0, false, 1.0, DURATION), "typing grows the block at once");
        assert!((tween.shown(1.0, DURATION) - 240.0).abs() < 0.01);
        assert!(!tween.retarget(100.0, true, 2.0, 0.0), "reduced motion");
        assert!((tween.shown(2.0, 0.0) - 100.0).abs() < 0.01);
    }
}
