//! What the preview of a clip only on a copy says while no frames play ([`paint`]): one small plate
//! at the picture's top left, the muted sign's twin at the top right (`ui_library`'s hover
//! overlay), so a picture that stands still never stands there without a sign (buffering shows).
//!
//! - **Waiting**: a ring that fills with what the wait needs and the words "Buffering 42%";
//!   "Connecting…" while the copy opens and "Buffering…" before the first count, the ring empty.
//! - **A copy that failed**: its sentence alone in one quiet line, cut with an ellipsis at the
//!   picture's width and whole in the tooltip. No ring, no red: the picture stays, and a click
//!   opens the clip in the Viewer, which offers "Try again".
//! - **One look.** The plate lies on the clip's picture, not on a surface of the theme, so it
//!   is the same in the light and the dark palette, like the overlay's other signs.
//! - **No motion.** The ring moves only when the count does; nothing here asks for a frame.
//!   The preview asks for the frames of a wait (`super`, Repaints).

use std::f32::consts::TAU;

use egui::accesskit::Role;
use egui::{Color32, Rect, Sense, Shape, Stroke, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::TypeRole;
use ui_theme::theme::{self};

/// The plate: as high and as far in as the overlay's muted sign, black at the same .55.
const HEIGHT: f32 = 28.0;
const INSET: f32 = 10.0;
const PLATE_ALPHA: u8 = 140;
/// The room the muted sign takes at the top right, with a gap to it.
const MUTED_ROOM: f32 = 28.0 + 8.0;
const PAD: f32 = 10.0;
/// The ring: 14 across, its line 2 wide, 6 before the words; its track as light as the
/// overlay's piece bars.
const RING_RADIUS: f32 = 6.0;
const RING_LINE: f32 = 2.0;
const RING_GAP: f32 = 7.0;
const TRACK_ALPHA: u8 = 77;
/// Points a full ring is drawn with (our own: 6 px radius shows no corner at 48).
const RING_POINTS: f32 = 48.0;

/// What the plate says (module doc).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Sign<'a> {
    /// The copy opens.
    Connecting,
    /// The play waits; how much of what it needs is held, once that is known.
    Buffering(Option<f32>),
    /// The copy did not open or its stream was lost: why, in the user's words.
    Failed(&'a str),
}

impl Sign<'_> {
    /// The plate's words.
    pub fn words(&self) -> String {
        match self {
            Self::Connecting => "Connecting\u{2026}".to_owned(),
            Self::Buffering(None) => "Buffering\u{2026}".to_owned(),
            Self::Buffering(Some(held)) => format!("Buffering {}%", percent(*held)),
            Self::Failed(why) => (*why).to_owned(),
        }
    }

    /// How far the ring is filled; `None` for a plate without a ring.
    fn ring(&self) -> Option<f32> {
        match self {
            Self::Connecting | Self::Buffering(None) => Some(0.0),
            Self::Buffering(Some(held)) => Some(held.clamp(0.0, 1.0)),
            Self::Failed(_) => None,
        }
    }
}

/// `held` as a whole percent that says 100 only when all is held.
fn percent(held: f32) -> u8 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped into 0..=100 first"
    )]
    let percent = (held.clamp(0.0, 1.0) * 100.0).floor() as u8;
    percent
}

/// Paints `sign` at the top left of the picture `frame` (module doc).
pub(super) fn paint(ui: &mut Ui, frame: Rect, sign: Sign<'_>) {
    let words = sign.words();
    let ring = sign.ring();
    let lead = if ring.is_some() { 2.0 * RING_RADIUS + RING_GAP } else { 0.0 };
    let room = (frame.width() - 2.0 * INSET - MUTED_ROOM - 2.0 * PAD - lead).max(0.0);
    let ink = theme::DARK.text_primary;
    let galley = text::line(ui, &words, TypeRole::Small.font(), ink, room);
    let size = vec2(2.0 * PAD + lead + galley.size().x, HEIGHT);
    let plate = Rect::from_min_size(frame.min + vec2(INSET, INSET), size);
    let response = ui.allocate_rect(plate, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &words));
    let painter = ui.painter().with_clip_rect(frame);
    painter.rect_filled(plate, HEIGHT / 2.0, Color32::from_black_alpha(PLATE_ALPHA));
    if let Some(filled) = ring {
        let center = pos2(plate.left() + PAD + RING_RADIUS, plate.center().y);
        let track = Stroke::new(RING_LINE, Color32::from_white_alpha(TRACK_ALPHA));
        painter.circle_stroke(center, RING_RADIUS, track);
        if filled > 0.0 {
            painter.add(Shape::line(arc(center, filled), Stroke::new(RING_LINE, Color32::WHITE)));
        }
    }
    let at = pos2(plate.left() + PAD + lead, plate.center().y - galley.size().y / 2.0);
    let is_cut = galley.elided;
    painter.galley(at, galley, ink);
    if is_cut {
        response.on_hover_text(words);
    }
}

/// The ring's filled part: from the top, clockwise, `filled` of the way round.
fn arc(center: egui::Pos2, filled: f32) -> Vec<egui::Pos2> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a count of points from 1 to 48"
    )]
    let steps = (filled * RING_POINTS).ceil().clamp(1.0, RING_POINTS) as u16;
    (0..=steps)
        .map(|step| {
            let angle = TAU * filled * f32::from(step) / f32::from(steps) - TAU / 4.0;
            center + RING_RADIUS * vec2(angle.cos(), angle.sin())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plate_says_how_far_the_wait_came_and_100_only_when_all_is_held() {
        assert_eq!(Sign::Connecting.words(), "Connecting\u{2026}");
        assert_eq!(Sign::Buffering(None).words(), "Buffering\u{2026}");
        assert_eq!(Sign::Buffering(Some(0.0)).words(), "Buffering 0%");
        assert_eq!(Sign::Buffering(Some(0.426)).words(), "Buffering 42%");
        assert_eq!(Sign::Buffering(Some(0.999)).words(), "Buffering 99%");
        assert_eq!(Sign::Buffering(Some(1.0)).words(), "Buffering 100%");
        assert_eq!(Sign::Failed("The storage refused the request.").ring(), None);
        // The ring's filled part starts at the top and ends where the count stands.
        let half = arc(pos2(10.0, 10.0), 0.5);
        let (first, last) = (half[0], half[half.len() - 1]);
        assert!((first - pos2(10.0, 4.0)).length() < 1e-3, "{first:?}");
        assert!((last - pos2(10.0, 16.0)).length() < 1e-3, "{last:?}");
    }
}
