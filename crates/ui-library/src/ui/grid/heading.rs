//! The wall's headings: a day's name and count, or a match's picture, score, result and facts with
//! a rule after them; and the sticky line that repeats the one at the view's top.
//!
//! A match's small pictures (what was built in it) stand after its facts, each naming itself under
//! the pointer. Where the room ends, whole sets are left out: half of one would read as all of it.

use std::path::PathBuf;

use egui::{Color32, Id, Rect, Role, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};

use super::super::{PAGE_PADDING, Page, card, layout};
use super::BAND_HEIGHT;
use crate::logic::derived::Section;

/// In the sticky line the words stand 12 under its top, on the frame at .94.
const BAND_TOP: f32 = 12.0;
const BAND_ALPHA: f32 = 0.94;
/// Between a heading's name and its count (`gap: 10px`).
const HEADING_GAP: f32 = tokens::GAP_10;
/// Where a line's baseline sits in its height, for Inter (ascent over line height, about).
const BASELINE_SHARE: f32 = 0.8;
/// The least room after a match's words for the rule to show (our own number).
const LEAST_RULE: f32 = 24.0;
/// A small picture's side, the room between two and the room between sets (our own numbers).
const PIECE: f32 = 24.0;
const PIECES_GAP: f32 = 2.0;
const SETS_GAP: f32 = tokens::GAP_10;

/// A day's heading: its name in 15/600 and its count in 13 px secondary, on one baseline 10
/// apart; a screen reader moves through the wall by its days.
pub(super) fn show(ui: &Ui, rect: Rect, index: usize, section: &Section) {
    let response = ui.interact(rect, Id::unique(("library day", index)), Sense::hover());
    let result = section.group.as_ref().and_then(|group| group.result.as_ref());
    let result = result.map(|(words, _)| format!(", {words}")).unwrap_or_default();
    let spoken = format!("{}{result}, {}", section.label, section.count);
    // The widget info gives the node its bounds; a heading is named by its label.
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &spoken));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Heading);
        node.set_label(spoken);
    });
    day_line(ui, rect, response.id, section);
}

/// A section's name and count from `rect`'s left, the count on the name's baseline 10 after it; a
/// match has its picture before them, its result between them, and its small pictures and a rule
/// after them.
fn day_line(ui: &Ui, rect: Rect, id: Id, section: &Section) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let palette = theme::palette(ui.ctx());
    let group = section.group.as_ref();
    let mut left = rect.left();
    let picture = group.and_then(|group| group.picture.as_deref());
    if let Some(picture) = picture.and_then(|file| card::portrait::texture(ui.ctx(), file)) {
        let side = Vec2::splat(card::portrait::SIDE);
        let at = Rect::from_min_size(pos2(left, rect.center().y - side.y / 2.0), side);
        let radius = tokens::RADIUS_CONTROL;
        egui::Image::new(&picture).corner_radius(radius).paint_at(ui, at);
        left = at.right() + HEADING_GAP;
    }
    let mut words = |words: &str, role: TypeRole, ink: Color32| {
        let room = (rect.right() - left).max(0.0);
        let galley = text::line(ui, words, role.font(), ink, room);
        let at = left;
        left += galley.size().x + HEADING_GAP;
        (at, galley)
    };
    let (name_at, name) = words(&section.label, TypeRole::Heading, palette.text_primary);
    // On a line taller than the words they stand at its middle.
    let line = layout::line_box(TypeRole::Heading.size());
    let top = rect.top() + ((rect.height() - line) / 2.0).max(0.0);
    if let Some((result, is_good)) = group.and_then(|group| group.result.as_ref()) {
        let ink = if *is_good { palette.success } else { palette.text_secondary };
        let (at, result) = words(result, TypeRole::Heading, ink);
        ui.painter().galley(pos2(at, top), result, ink);
    }
    let (count_at, count) = words(&section.count, TypeRole::Body, palette.text_secondary);
    if let Some(group) = group {
        left = pieces(ui, rect, (id, left), &group.pictures);
    }
    if group.is_some() && rect.right() - left >= LEAST_RULE {
        let rule = Stroke::new(1.0, palette.line);
        ui.painter().hline(left..=rect.right(), rect.center().y.round() + 0.5, rule);
    }
    // Same family: the baseline sits at the same share of each line's height.
    let down = (name.size().y - count.size().y) * BASELINE_SHARE;
    ui.painter().galley(pos2(name_at, top), name, palette.text_primary);
    ui.painter().galley(pos2(count_at, top + down), count, palette.text_secondary);
}

/// Paints the sets of small pictures from `left` on in `rect`, as many as fit whole; where they end.
/// They stand on a dark ground of their own: augments are drawn white for one.
fn pieces(ui: &Ui, rect: Rect, (id, mut left): (Id, f32), sets: &[Vec<(PathBuf, String)>]) -> f32 {
    let mut number = 0_usize;
    for set in sets {
        let set: Vec<_> = set
            .iter()
            .filter_map(|(file, name)| Some((card::portrait::texture(ui.ctx(), file)?, name)))
            .collect();
        #[expect(clippy::cast_precision_loss, reason = "a match has a few pictures")]
        let width = set.len() as f32 * (PIECE + PIECES_GAP);
        if left + width > rect.right() {
            break;
        }
        for (picture, name) in &set {
            let at = pos2(left, rect.center().y - PIECE / 2.0);
            let at = Rect::from_min_size(at, Vec2::splat(PIECE));
            let response = ui.interact(at, id.with(("piece", number)), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Image, true, name.as_str()));
            response.on_hover_text(name.as_str());
            let ground = Color32::from_black_alpha(card::PILL_ALPHA);
            ui.painter().rect_filled(at, tokens::RADIUS_TILE, ground);
            egui::Image::new(picture).corner_radius(tokens::RADIUS_TILE).paint_at(ui, at);
            left = at.right() + PIECES_GAP;
            number += 1;
        }
        if !set.is_empty() {
            left += SETS_GAP - PIECES_GAP;
        }
    }
    left
}

/// The sticky day line over the wall's top while scrolled down, naming day `day`.
pub(super) fn band(ui: &Ui, wall: Rect, page: &Page<'_>, day: Option<usize>) {
    let Some(section) = day.and_then(|day| page.derived.sections().get(day)) else {
        return;
    };
    let palette = theme::palette(ui.ctx());
    let rect = Rect::from_min_size(wall.min, vec2(wall.width(), BAND_HEIGHT));
    ui.painter().rect_filled(rect, 0, palette.frame.gamma_multiply(BAND_ALPHA));
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, palette.line));
    let line = layout::line_box(TypeRole::Heading.size());
    // A match's picture fills the band around the words' own line.
    let words = Rect::from_min_size(
        pos2(rect.left() + PAGE_PADDING, rect.top() + BAND_TOP),
        vec2(rect.width() - 2.0 * PAGE_PADDING, line),
    );
    day_line(ui, words, Id::unique("library day band"), section);
}
