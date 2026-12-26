//! The widget: the frame "contain" in the caller's rect, covering it when only slivers would
//! show beside it ([`crate::render::fit`], UL-11), and the repaint policy (UR-04).
//!
//! - Playing, the player asks for the next frame when it is due, at most one interval later; the
//!   interval is the longer of the clip's frame at the rate and speed and the display's refresh,
//!   so a 144 Hz clip on a 60 Hz display repaints at 60 Hz, a 30 fps clip at 30 fps, the same clip
//!   at four times at 60 Hz and at a quarter speed at 7.5 Hz. Backwards no frame is queued: one interval, or a decoded frame's wake.
//! - A play that waits for its first picture (`transport`, The first picture) asks for nothing: the
//!   clock stands, and the decode thread wakes the UI with that picture. A starved source's end is
//!   told by whoever set it ([`Player::set_starved`]).
//! - Paused, it asks for nothing: a seek's frame arrives with the decode thread's wake. The one
//!   exception is a scrub waiting for its rest: one repaint when [`REST`] is up.
//! - Hidden (minimized), it asks for nothing at all; the sound plays on in its callback, and the
//!   picture catches up when the window shows again.
//!
//! Release: a closed clip's GL objects go in a paint callback of the next pass that shows the
//! player. egui drops the shapes of a pass it discards (a height that starts to ease, a new grid)
//! and runs the UI again in the same frame, so a later pass of the frame that asked asks again
//! ([`crate::render::Surface::release_again`]). Before, the release went with the discarded pass,
//! and the renderer, its GL interop and NVDEC's CUDA context stayed until the next clip was drawn
//! and closed.
//!
//! egui does not know the display's rate (eframe leaves `predicted_dt` at 60 Hz); the app reports
//! it with [`set_display_hz`].

use std::time::Duration;

use bsp_model::time::TimeSpan;
use egui::{Context, Id, Painter, Rect, Ui};
use ui_theme::theme::motion::Presence;

use super::{Player, REST};
use crate::clock::{repaint_after, span_to_duration};
use crate::rate::{Rate, Speed};
use crate::render::fit;
use crate::state::PlayerState;

/// The display rate when the app has not reported one.
const DEFAULT_HZ: f32 = 60.0;
/// The shortest interval: 1000 Hz. Our guard against a bogus reported rate.
const MIN_INTERVAL: Duration = Duration::from_millis(1);

fn display_id() -> Id {
    Id::unique("ui-player display hz")
}

/// Reports the display's refresh rate in Hz to every player of `ctx`.
pub fn set_display_hz(ctx: &Context, hz: f32) {
    ctx.data_mut(|data| data.insert_temp(display_id(), hz));
}

/// One refresh of the display. The reciprocal is taken in `f64`: in `f32` a 20 Hz display would
/// wait 50.000001 ms.
fn display_interval(ctx: &Context) -> Duration {
    let reported = ctx.data(|data| data.get_temp::<f32>(display_id())).unwrap_or(DEFAULT_HZ);
    let hz = if reported.is_finite() && reported > 0.0 { reported } else { DEFAULT_HZ };
    Duration::from_secs_f64(1.0 / f64::from(hz)).max(MIN_INTERVAL)
}

/// [`Player::show`].
pub(super) fn show(player: &mut Player, ui: &mut Ui, rect: Rect) {
    player.update();
    let painter = ui.painter_at(rect);
    release(player, &painter);
    if let Some(clip) = &player.clip {
        let frame = fit(rect, clip.width, clip.height);
        player.surface.show(&painter, frame, player.frames.take_upload());
    }
    ask_repaint(player, ui.ctx());
}

/// Frees a closed clip's GL objects at this frame's paint (module doc, Release).
fn release(player: &mut Player, painter: &Painter) {
    let ctx = painter.ctx();
    let now = (ctx.cumulative_frame_nr(), ctx.cumulative_pass_nr());
    if std::mem::take(&mut player.release) {
        player.surface.release(painter);
    } else if player.released_in.is_some_and(|(frame, pass)| frame == now.0 && pass != now.1) {
        player.surface.release_again(painter);
    } else {
        return;
    }
    player.released_in = Some(now);
}

pub(super) fn ask_repaint(player: &Player, ctx: &Context) {
    if Presence::of(ctx) == Presence::Hidden || player.held.is_some() {
        return;
    }
    if player.state == PlayerState::Playing {
        let pace = (player.rate, player.speed);
        let interval = frame_interval(player, pace).max(display_interval(ctx));
        let upcoming = player.frames.upcoming();
        ctx.request_repaint_after(repaint_after(upcoming, player.position(), pace, interval));
    } else if let Some(scrub) = player.scrub {
        let left = REST - player.env.clock.now().since(scrub.since);
        ctx.request_repaint_after(span_to_duration(left).max(MIN_INTERVAL));
    }
}

/// The time between two of the clip's frames at `rate` and `speed`.
fn frame_interval(player: &Player, (rate, speed): (Rate, Speed)) -> Duration {
    let clip = player.clip.as_ref();
    let frame = clip.map_or(TimeSpan::ZERO, |clip| clip.frame_rate.frame_duration());
    // Percent of real time, at least the slowest speed's.
    let pace = u32::try_from(rate.times().unsigned_abs()).unwrap_or(1).max(1)
        * u32::from(speed.percent()).max(1);
    (span_to_duration(frame) * 100 / pace).max(MIN_INTERVAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_display_interval_is_exact_for_a_reported_rate() {
        // A 20 Hz display waits exactly 50 ms, not the 50.000001 ms of an f32 reciprocal.
        let ctx = Context::default();
        set_display_hz(&ctx, 20.0);
        assert_eq!(display_interval(&ctx), Duration::from_millis(50));
        set_display_hz(&ctx, 144.0);
        assert_eq!(display_interval(&ctx), Duration::from_nanos(6_944_444));
        set_display_hz(&ctx, f32::NAN);
        assert_eq!(display_interval(&ctx), Duration::from_nanos(16_666_667), "a bogus rate");
        let unreported = Context::default();
        assert_eq!(display_interval(&unreported), Duration::from_nanos(16_666_667));
    }
}
