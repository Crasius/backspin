//! The badges under a game's banner (`crate::logic::integrations::badges`): one row between the
//! banner and the columns of the Auto clips tab, wrapping only when the page runs out of width. A
//! game without badges has no row and keeps the page's height.
//!
//! - **A badge** is a pill on the raised fill: the sign of what it is about, then its words in the
//!   primary text (the chips' badge, `ui_widgets::controls::chips`), so it reads 4.5:1 whatever
//!   its mark. Its hint is its tooltip.
//! - **Its mark** never lives in colour alone: a check after the words in the success ink when the
//!   game is set to what the badge needs; for a warning the warning sign takes the sign's place
//!   and the pill gets a 1 px edge in the warning ink, so the warning shows without hovering.
//!   For a screen reader a badge is a label of its words with the check as its toggled state;
//!   its hint is its tooltip there too.

use egui::accesskit::Role;
use egui::{Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};

use crate::logic::integrations::badges::{Badge, Mark, Sign};
use bsp_integration::FactKind;

/// A badge's height (our own number: its 16 px sign with 4 px above and below).
const HEIGHT: f32 = 24.0;
/// Inside the pill, before the sign and after the words.
const PAD: f32 = tokens::SPACE_S;
/// Between the sign and the words, and the words and the check.
const GAP: f32 = tokens::GAP_6;
/// Between two badges, beside and below.
const BETWEEN: f32 = tokens::SPACE_S;

/// The sign of `sign` (module doc).
const fn icon(sign: Sign) -> icons::Icon {
    match sign {
        Sign::Fact(FactKind::Screen) => icons::MONITOR,
        Sign::Fact(FactKind::Unsupported) => icons::PROHIBIT,
        Sign::Fact(FactKind::Note) => icons::INFO,
        Sign::Language => icons::GLOBE,
        Sign::Colours => icons::PALETTE,
    }
}

/// The row of `badges` at the page's width (module doc); nothing for none.
pub(super) fn row(ui: &mut Ui, badges: &[&Badge]) {
    if badges.is_empty() {
        return;
    }
    let palette = theme::palette(ui.ctx());
    let width = ui.available_width();
    let laid: Vec<_> = badges
        .iter()
        .map(|badge| {
            let words = text::line(
                ui,
                &badge.label,
                TypeRole::Small.font(),
                palette.text_primary,
                (width - 2.0 * PAD - tokens::ICON - 2.0 * GAP - tokens::ICON_SMALL).max(1.0),
            );
            let check = if badge.mark == Mark::Set { GAP + tokens::ICON_SMALL } else { 0.0 };
            let size = vec2(PAD + tokens::ICON + GAP + words.size().x + check + PAD, HEIGHT);
            (badge, words, size)
        })
        .collect();
    // Places each badge after the last, on the next line when it would pass the width.
    let mut at = vec2(0.0, 0.0);
    let mut places = Vec::with_capacity(laid.len());
    for (_, _, size) in &laid {
        if at.x > 0.0 && at.x + size.x > width {
            at = vec2(0.0, at.y + HEIGHT + BETWEEN);
        }
        places.push(at);
        at.x += size.x + BETWEEN;
    }
    let height = at.y + HEIGHT;
    let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    for (index, ((badge, words, size), place)) in laid.into_iter().zip(places).enumerate() {
        let rect = Rect::from_min_size(area.min + place, size);
        let id = ui.make_persistent_id(("ui-settings game badge", index));
        let response = ui.interact(rect, id, Sense::hover());
        let is_set = badge.mark == Mark::Set;
        response.widget_info(|| WidgetInfo::selected(Role::Label, true, is_set, &*badge.label));
        let (sign, ink, edge) = match badge.mark {
            Mark::Warning => (icons::WARNING, palette.warning, Stroke::new(1.0, palette.warning)),
            _ => (icon(badge.sign), palette.text_secondary, Stroke::NONE),
        };
        ui.painter().rect(rect, tokens::RADIUS_PILL, palette.raise, edge, StrokeKind::Inside);
        let middle = rect.center().y;
        let sign_at = pos2(rect.left() + PAD + tokens::ICON / 2.0, middle);
        ui_widgets::glyph::paint(ui, sign, sign_at, tokens::ICON, ink);
        let words_left = rect.left() + PAD + tokens::ICON + GAP;
        let words_right = words_left + words.size().x;
        ui.painter().galley(
            pos2(words_left, middle - words.size().y / 2.0),
            words,
            palette.text_primary,
        );
        if badge.mark == Mark::Set {
            let check_at = pos2(words_right + GAP + tokens::ICON_SMALL / 2.0, middle);
            ui_widgets::glyph::paint(
                ui,
                icons::CHECK,
                check_at,
                tokens::ICON_SMALL,
                palette.success,
            );
        }
        response.on_hover_text(&*badge.hint);
    }
}
