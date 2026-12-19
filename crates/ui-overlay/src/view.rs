//! How much of the picture the canvas shows: one zoom and one centre, the same at the picture level
//! and inside the keys (`crate::canvas`).
//!
//! - **Fit** is zoom 1: the picture fitted in its room, the parts true to the picture. A zoom
//!   above it scales the picture about the point of it that shows at the room's centre
//!   ([`View::centre`], in fractions of the picture). The picture always covers its fitted rect,
//!   so no ground shows beside it once it is zoomed in ([`View::clamped`]).
//! - **The wheel** zooms at the pointer: the point of the picture under the pointer stays under
//!   it ([`View::zoomed_at`]), up to [`MOST_ZOOM`] (ours).
//! - **Stepping into the keys** frames their box with a margin in the room left beside a panel
//!   that covers the picture ([`View::framing`]); a key is drawn at most [`MOST_KEY`] points.
//! - **The move** between two views takes [`motion::MEDIUM`] (180 ms) on the app's entering curve
//!   and asks for frames only while it runs; under reduced motion the view changes at once
//!   ([`Camera`]).
//!
//! Every place on the picture is a fraction of it (`crate::rules`), so the parts, the snap lines
//! and the hit tests follow the zoomed picture rect without a transform of their own.

use egui::{Pos2, Rect, Vec2, pos2, vec2};
use ui_theme::theme::motion;

/// The largest zoom over Fit (ours: a 1080p picture's pixel at about four screen points on a
/// 1440 by 900 window).
pub const MOST_ZOOM: f32 = 8.0;
/// A key unit drawn at most this large when stepping in (ours, the old stage's 128).
pub const MOST_KEY: f32 = 128.0;
/// One wheel notch (50 points of scroll) zooms by this factor (ours).
const NOTCH: f32 = 1.25;
const NOTCH_POINTS: f32 = 50.0;

/// What the canvas shows of the picture (module doc).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// 1 is Fit.
    pub zoom: f32,
    /// The point of the picture at the centre of the fitted rect, in fractions of the picture.
    pub centre: Vec2,
}

impl Default for View {
    fn default() -> Self {
        Self::FIT
    }
}

impl View {
    pub const FIT: Self = Self { zoom: 1.0, centre: vec2(0.5, 0.5) };

    pub fn is_fit(self) -> bool {
        (self.zoom - 1.0).abs() < 0.005
    }

    /// The picture on screen while `fit` is its fitted rect.
    pub fn picture(self, fit: Rect) -> Rect {
        let size = fit.size() * self.zoom;
        Rect::from_min_size(fit.center() - self.centre * size, size)
    }

    /// The view that puts the picture at `picture` while `fit` is its fitted rect.
    pub fn of_picture(fit: Rect, picture: Rect) -> Self {
        let zoom = picture.width() / fit.width().max(f32::EPSILON);
        let centre = (fit.center() - picture.min) / picture.size().max(Vec2::splat(f32::EPSILON));
        Self { zoom, centre }
    }

    /// This view within its bounds: zoom 1 to [`MOST_ZOOM`], the picture covering `fit`.
    #[must_use]
    pub fn clamped(self) -> Self {
        let zoom = self.zoom.clamp(1.0, MOST_ZOOM);
        let half = 0.5 / zoom;
        let centre =
            vec2(self.centre.x.clamp(half, 1.0 - half), self.centre.y.clamp(half, 1.0 - half));
        Self { zoom, centre }
    }

    /// The point of the picture under `at` on screen, in fractions of the picture.
    pub fn to_picture(self, fit: Rect, at: Pos2) -> Vec2 {
        let picture = self.picture(fit);
        (at - picture.min) / picture.size().max(Vec2::splat(f32::EPSILON))
    }

    /// Where the point `share` of the picture stands on screen.
    pub fn to_screen(self, fit: Rect, share: Vec2) -> Pos2 {
        let picture = self.picture(fit);
        picture.min + share * picture.size()
    }

    /// The view zoomed by `factor` with the point under `pointer` kept under it (module doc).
    #[must_use]
    pub fn zoomed_at(self, fit: Rect, pointer: Pos2, factor: f32) -> Self {
        let held = self.to_picture(fit, pointer);
        let zoom = (self.zoom * factor).clamp(1.0, MOST_ZOOM);
        let size = fit.size() * zoom;
        let min = pointer - held * size;
        Self { zoom, centre: (fit.center() - min) / size }.clamped()
    }

    /// The view moved by `by` points on screen (a drag on the ground).
    #[must_use]
    pub fn panned(self, fit: Rect, by: Vec2) -> Self {
        let size = fit.size() * self.zoom;
        Self { centre: self.centre - by / size, ..self }.clamped()
    }

    /// The factor `scroll` points of the wheel zoom by.
    pub fn wheel_factor(scroll: f32) -> f32 {
        NOTCH.powf(scroll / NOTCH_POINTS)
    }

    /// The view that shows `target` (a rect on the picture at Fit, the keys' box) with `margin`
    /// points of it around it at Fit scaled along, as large as fits `room` (the part of the
    /// canvas no panel covers), centred in `room` as far as the picture reaches; `unit` is a key
    /// unit at Fit, which is drawn at most [`MOST_KEY`] points (module doc).
    pub fn framing(fit: Rect, room: Rect, (target, margin): (Rect, f32), unit: f32) -> Self {
        let framed = target.expand(margin);
        let across = room.width() / framed.width().max(1.0);
        let down = room.height() / framed.height().max(1.0);
        let most = (MOST_KEY / unit.max(f32::EPSILON)).min(MOST_ZOOM);
        let zoom = across.min(down).min(most).max(1.0);
        let share = (target.center() - fit.min) / fit.size().max(Vec2::splat(f32::EPSILON));
        let size = fit.size() * zoom;
        let min = room.center() - share * size;
        let view = Self { zoom, centre: (fit.center() - min) / size }.clamped();
        // The picture's edge may have held the box out of the room's middle; it never leaves the
        // room for it.
        let shown = view.box_of(fit, target);
        let mut shift = Vec2::ZERO;
        if shown.left() < room.left() {
            shift.x = room.left() - shown.left();
        } else if shown.right() > room.right() {
            shift.x = room.right() - shown.right();
        }
        if shown.top() < room.top() {
            shift.y = room.top() - shown.top();
        } else if shown.bottom() > room.bottom() {
            shift.y = room.bottom() - shown.bottom();
        }
        Self { centre: view.centre - shift / size, ..view }
    }

    /// Where `target`, a rect on the picture at Fit, stands in this view.
    pub fn box_of(self, fit: Rect, target: Rect) -> Rect {
        let share = |at: Pos2| (at - fit.min) / fit.size().max(Vec2::splat(f32::EPSILON));
        Rect::from_min_max(
            self.to_screen(fit, share(target.min)),
            self.to_screen(fit, share(target.max)),
        )
    }

    /// The part of the picture `fit` shows, in fractions of the picture: what the map outlines.
    pub fn seen(self, fit: Rect) -> Rect {
        let from = self.to_picture(fit, fit.min);
        let to = self.to_picture(fit, fit.max);
        Rect::from_min_max(pos2(from.x, from.y), pos2(to.x, to.y))
    }
}

/// The view and its move between two views (module doc, The move).
#[derive(Clone, Copy, Debug, Default)]
pub struct Camera {
    from: View,
    to: View,
    /// The input time the move started; `None` for a move that starts on the next frame.
    started: Option<f64>,
}

impl Camera {
    /// The view the camera rests at, or moves to.
    pub fn aim(&self) -> View {
        self.to
    }

    /// Moves to `to` from where the camera stands at `now`; the move starts on the next frame
    /// drawn when `now` is `None`.
    pub fn go(&mut self, to: View, now: Option<f64>, fit: Rect, seconds: f32) {
        let from = match now {
            Some(now) => self.at(now, fit, seconds),
            None => self.to,
        };
        *self = Self { from, to, started: now };
    }

    /// Jumps to `to`, no move.
    pub fn set(&mut self, to: View) {
        *self = Self { from: to, to, started: Some(f64::NEG_INFINITY) };
    }

    /// The view at `now` of a move that takes `seconds`; a move that waited for its first frame
    /// starts at `now`.
    pub fn at(&self, now: f64, fit: Rect, seconds: f32) -> View {
        let progress = self.progress(now, seconds);
        if progress >= 1.0 {
            return self.to;
        }
        let eased = motion::ease_out(progress);
        let (from, to) = (self.from.picture(fit), self.to.picture(fit));
        let lerp = |a: Pos2, b: Pos2| a + (b - a) * eased;
        View::of_picture(fit, Rect::from_min_max(lerp(from.min, to.min), lerp(from.max, to.max)))
    }

    /// How far the move is, 0 to 1.
    fn progress(&self, now: f64, seconds: f32) -> f32 {
        let Some(started) = self.started else { return if seconds > 0.0 { 0.0 } else { 1.0 } };
        if seconds <= 0.0 {
            return 1.0;
        }
        ui_theme::narrow(((now - started) / f64::from(seconds)).clamp(0.0, 1.0))
    }

    /// Starts a waiting move at `now`; whether a move is under way at `now`, which asks for the
    /// next frame.
    pub fn tick(&mut self, now: f64, seconds: f32) -> bool {
        if self.started.is_none() {
            self.started = Some(now);
        }
        self.progress(now, seconds) < 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit() -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), vec2(1600.0, 900.0))
    }

    fn near(a: Pos2, b: Pos2) -> bool {
        (a - b).length() < 0.01
    }

    /// Fit shows the fitted picture; a view of a picture rect gives that rect back.
    #[test]
    fn fit_is_the_fitted_picture_and_a_view_round_trips() {
        assert_eq!(View::FIT.picture(fit()), fit());
        let zoomed = Rect::from_min_size(pos2(-700.0, -400.0), vec2(4800.0, 2700.0));
        let view = View::of_picture(fit(), zoomed);
        assert!((view.zoom - 3.0).abs() < 1e-4);
        let back = view.picture(fit());
        assert!(near(back.min, zoomed.min) && near(back.max, zoomed.max), "{back:?}");
    }

    /// The wheel keeps the point under the pointer where it is, at every zoom.
    #[test]
    fn a_zoom_at_the_pointer_keeps_the_point_under_the_pointer() {
        let pointer = pos2(700.0, 400.0);
        let mut view = View::FIT;
        for factor in [1.25, 2.0, 1.6, 0.5] {
            let held = view.to_picture(fit(), pointer);
            view = view.zoomed_at(fit(), pointer, factor);
            assert!(near(view.to_screen(fit(), held), pointer), "{view:?}");
        }
        assert!(view.zoom > 1.0);
        let out = view.zoomed_at(fit(), pointer, 0.01);
        assert_eq!(out, View::FIT, "never under Fit");
        let most = View::FIT.zoomed_at(fit(), pointer, 1000.0);
        assert!((most.zoom - MOST_ZOOM).abs() < 1e-4);
    }

    /// A zoomed or panned picture always covers its fitted rect.
    #[test]
    fn the_picture_always_covers_its_fitted_rect() {
        let corner = View::FIT.zoomed_at(fit(), fit().min, 3.0).panned(fit(), vec2(5000.0, 5000.0));
        assert!(corner.picture(fit()).expand(0.01).contains_rect(fit()), "{corner:?}");
        assert!(near(corner.picture(fit()).min, fit().min), "held at the top left corner");
    }

    /// Stepping in frames the box with its margin in the room beside a panel, a key at most
    /// 128 points; stepping out is Fit again.
    #[test]
    fn stepping_in_fits_the_box_with_its_margin_and_out_is_fit() {
        // A keyboard of 4.5 by 3 keys of 40 points in the lower left of the picture.
        let keys = Rect::from_min_size(pos2(200.0, 700.0), vec2(180.0, 120.0));
        let room = fit().with_max_x(fit().right() - 340.0).shrink(24.0);
        let view = View::framing(fit(), room, (keys, 40.0), 40.0);
        let shown = view.box_of(fit(), keys);
        assert!(room.expand(0.5).contains_rect(shown), "{shown:?} in {room:?}");
        assert!(view.zoom > 2.0, "the keys large: {view:?}");
        assert!(40.0 * view.zoom <= MOST_KEY + 0.01, "a key at most 128 points");
        // A box in the middle of the room is centred in it.
        let middle = Rect::from_center_size(fit().center(), vec2(100.0, 60.0));
        let centred = View::framing(fit(), fit(), (middle, 10.0), 10.0).box_of(fit(), middle);
        assert!(near(centred.center(), fit().center()), "{centred:?}");
        let mut camera = Camera::default();
        camera.set(view);
        camera.go(View::FIT, Some(10.0), fit(), 0.18);
        assert_eq!(camera.at(10.0, fit(), 0.18), view, "from where it stood");
        assert_eq!(camera.at(10.2, fit(), 0.18), View::FIT, "out at Fit");
        assert!(camera.tick(10.09, 0.18) && !camera.tick(10.3, 0.18));
    }

    /// Hit tests go through the zoom: a part's rect on the zoomed picture is the zoomed point of
    /// its rect at Fit, so a point on it at Fit is on it zoomed.
    #[test]
    fn a_hit_test_goes_through_the_zoom() {
        let place = bsp_model::clip::overlay::MousePart::default().place;
        let view = View::FIT.zoomed_at(fit(), pos2(1500.0, 800.0), 3.0);
        let at_fit = crate::rules::pad_rect(place, fit());
        let zoomed = crate::rules::pad_rect(place, view.picture(fit()));
        let boxed = view.box_of(fit(), at_fit);
        assert!(near(zoomed.min, boxed.min) && near(zoomed.max, boxed.max), "{zoomed:?} {boxed:?}");
        let inside = at_fit.center();
        let share = (inside - fit().min) / fit().size();
        assert!(zoomed.contains(view.to_screen(fit(), share)));
        let seen = view.seen(fit());
        assert!(seen.width() < 0.34 && seen.min.x > 0.0, "{seen:?}");
    }
}
