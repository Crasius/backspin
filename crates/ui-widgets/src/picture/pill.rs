//! What answers a key without the chrome, and the rest line:
//!
//! - [`pill`] (`.osd`): 48 high and round, the graphite of the window at 86 % inside a 1 px white
//!   edge at 12 %; its lead (a 20 px icon, the speaker with a 96 wide bar, or a moment's plate),
//!   its words in 16/600 and their second part in 16/500 secondary words. A screen reader reads it
//!   as a status.
//! - [`flash`] (`.flash`): the 88 round disc of play or pause, the graphite at 60 % inside the
//!   same edge, a 36 px icon.
//! - [`rest_line`] (`.hair`): 3 px at the window's foot, white at 16 % with the played part at
//!   82 %, the moments as 5 px dots in their kinds' colours with a 1 px dark ring.

use egui::accesskit::Role;
use egui::{Color32, Id, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::icons::{self, Icon};
use ui_theme::theme::tokens::full;

use super::{PALETTE, black, white};
use crate::controls::filmstrip::Follow;
use crate::controls::filmstrip::plates::{self, Plate};

/// The pill's room: 16 inside at the left, 20 at the right, 10 between its parts.
const PILL_LEFT: f32 = 16.0;
const PILL_RIGHT: f32 = 20.0;
const PILL_GAP: f32 = 10.0;
/// The volume bar's thickness.
const BAR: f32 = 4.0;

/// What leads a pill's words.
#[derive(Debug, Clone, Copy)]
pub enum Lead<'a> {
    Icon(Icon, Color32),
    /// The speaker and the bar filled to this share.
    Volume(f32),
    Plate(&'a Plate),
}

/// Paints the pill of `lead`, `words` and `aside` centred on `bottom_center`'s x with its foot
/// there, at `alpha`; its rect.
pub fn pill(
    ui: &Ui,
    bottom_center: Pos2,
    (lead, words, aside): (Lead<'_>, &str, Option<&str>),
    alpha: f32,
) -> Rect {
    let strong = text::line(ui, words, full::PILL.font(), PALETTE.text_primary, f32::INFINITY);
    let second = aside.map(|aside| {
        text::line(ui, aside, full::PILL_ASIDE.font(), PALETTE.text_secondary, f32::INFINITY)
    });
    let lead_width = match lead {
        Lead::Icon(..) => full::BUTTON_ICON,
        Lead::Volume(_) => full::BUTTON_ICON + PILL_GAP + full::PILL_BAR,
        Lead::Plate(plate) => plate.width,
    };
    let second_width = second.as_ref().map_or(0.0, |galley| PILL_GAP + galley.size().x);
    let width = PILL_LEFT + lead_width + PILL_GAP + strong.size().x + second_width + PILL_RIGHT;
    let rect = Rect::from_min_size(
        pos2(bottom_center.x - width / 2.0, bottom_center.y - full::PILL_HEIGHT),
        vec2(width, full::PILL_HEIGHT),
    );
    let read = ui.interact(rect, Id::unique("picture pill"), Sense::hover());
    read.widget_info(|| {
        let said = aside.map_or_else(|| words.to_owned(), |aside| format!("{words}, {aside}"));
        WidgetInfo::labeled(Role::Status, true, said)
    });
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(alpha);
    painter.rect(
        rect,
        full::PILL_HEIGHT / 2.0,
        PALETTE.frame.gamma_multiply(0.86),
        Stroke::new(1.0, white(0.12)),
        StrokeKind::Inside,
    );
    let middle = rect.center().y;
    let mut left = rect.left() + PILL_LEFT;
    match lead {
        Lead::Icon(icon, ink) => {
            icons::paint(
                &painter,
                icon,
                pos2(left + full::BUTTON_ICON / 2.0, middle),
                full::BUTTON_ICON,
                ink,
            );
        }
        Lead::Volume(share) => {
            let speaker = pos2(left + full::BUTTON_ICON / 2.0, middle);
            icons::paint(
                &painter,
                icons::SPEAKER_HIGH,
                speaker,
                full::BUTTON_ICON,
                PALETTE.text_primary,
            );
            let bar = Rect::from_min_size(
                pos2(left + full::BUTTON_ICON + PILL_GAP, middle - BAR / 2.0),
                vec2(full::PILL_BAR, BAR),
            );
            painter.rect_filled(bar, BAR / 2.0, white(0.24));
            let filled =
                Rect::from_min_size(bar.min, vec2(bar.width() * share.clamp(0.0, 1.0), BAR));
            painter.rect_filled(filled, BAR / 2.0, PALETTE.text_primary);
        }
        Lead::Plate(plate) => {
            let centred = plate.moved_to(pos2(left + plate.width / 2.0, middle));
            plates::paint(&painter, &centred);
        }
    }
    left += lead_width + PILL_GAP;
    let top = |height: f32| middle - height / 2.0;
    let strong_size = strong.size();
    painter.galley(pos2(left, top(strong_size.y)), strong, PALETTE.text_primary);
    if let Some(second) = second {
        let at = pos2(left + strong_size.x + PILL_GAP, top(second.size().y));
        painter.galley(at, second, PALETTE.text_secondary);
    }
    rect
}

/// Paints the play flash with `icon` centred on `center` at `alpha`.
pub fn flash(ui: &Ui, center: Pos2, icon: Icon, alpha: f32) {
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(alpha);
    let radius = full::FLASH / 2.0;
    painter.circle(
        center,
        radius - 0.5,
        PALETTE.frame.gamma_multiply(0.6),
        Stroke::new(1.0, white(0.12)),
    );
    icons::paint(&painter, icon, center, full::FLASH_ICON, PALETTE.text_primary);
}

/// Paints the rest line along the foot of `rect`: up to the playhead in the played white, and a dot
/// in each colour of `dots` at its share of the line.
pub fn rest_line(
    ui: &Ui,
    rect: Rect,
    follow: Follow<'_>,
    dots: impl Iterator<Item = (f32, Color32)>,
) {
    let line = Rect::from_min_max(pos2(rect.left(), rect.bottom() - full::REST_LINE), rect.max);
    let painter = ui.painter();
    painter.rect_filled(line, 0, white(0.16));
    let played = move |played: f32| {
        let width = line.width() * played.clamp(0.0, 1.0);
        let filled = Rect::from_min_size(line.min, vec2(width, line.height()));
        vec![Shape::rect_filled(filled, 0, white(0.82))]
    };
    follow(painter, line, Box::new(played));
    let y = line.bottom() + 1.0 - full::REST_DOT / 2.0;
    for (at, color) in dots {
        let center = pos2(line.left() + line.width() * at.clamp(0.0, 1.0), y);
        painter.circle(center, full::REST_DOT / 2.0, color, Stroke::new(1.0, black(0.6)));
    }
}
