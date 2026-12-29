//! The active filters as chips in a slim row over the wall (module doc of `super`): the game by
//! its name, each other filter by its field and value ("Map `de_nuke`"), Favourites; each with
//! a remove cross named "Remove filter …", and Clear all after them once there are two.
//!
//! What add-ons add over the wall stands at the row's right end (`crate::ui::added::tools`).
//!
//! The row stands only while a filter is on or an add-on adds something, and wraps where the wall
//! is narrow; the wall takes what it leaves. While the first scan runs the game's name is not known
//! yet, so its chip is a placeholder, not the game's id.

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Color32, Id, Rect, Response, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::feedback::skeleton::{self, Loading};
use ui_widgets::layout::row;
use ui_widgets::{focus, glyph};

use crate::logic::derived::Chip;
use crate::logic::filter::Field;
use crate::ui::added::tools;
use crate::ui::{PAGE_PADDING, Page};

/// Above the row, and between its chips and its lines.
const TOP: f32 = tokens::GAP_10;
const GAP: f32 = tokens::GAP_6;
const HEIGHT: f32 = tokens::CONTROL_HEIGHT_SMALL;
/// A chip's parts, as the tag chip's (`.tg`): the room before its words, its round remove
/// button with the cross, and the gaps around that.
const LEFT: f32 = tokens::GAP_10;
const RIGHT: f32 = tokens::SPACE_XS;
const REMOVE: f32 = 20.0;
const REMOVE_GAP: f32 = tokens::SPACE_2XS;
const CROSS: f32 = 14.0;
/// Between a chip's field and its value, and the widest value before it ends in an ellipsis
/// (our own numbers).
const PREFIX_GAP: f32 = 5.0;
const VALUE_MAX: f32 = 240.0;
/// Between the chips and what add-ons put at the row's end.
const TOOLS_GAP: f32 = tokens::SPACE_L;
/// Beside the words of Clear all, and the game chip's placeholder while the library loads.
const CLEAR_PAD: f32 = tokens::SPACE_S;
const LOADING_WIDTH: f32 = 132.0;

/// Draws the chips at the top of `wall`; the part of `wall` under them.
pub(in crate::ui) fn show(ui: &mut Ui, wall: Rect, page: &mut Page<'_>) -> Rect {
    let tools = tools::of(page);
    if page.derived.chips().is_empty() && tools.is_none() {
        return wall;
    }
    let band = Rect::from_min_max(
        pos2(wall.left() + PAGE_PADDING, wall.top() + TOP),
        pos2(wall.right() - PAGE_PADDING, wall.bottom()),
    );
    let beside = tools.as_ref().map_or(0.0, |tools| tools.width(ui) + TOOLS_GAP);
    let is_loading = !page.model.is_scanned();
    let mut dropped = None;
    let mut cleared = false;
    let chips_band = band.with_max_x((band.right() - beside).max(band.left()));
    let used = ui_widgets::within(ui, chips_band, |ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        let chips = page.derived.chips();
        let row = ui.horizontal_wrapped(|ui| {
            for chip in chips {
                if is_loading && chip.field == Field::Game {
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(LOADING_WIDTH, HEIGHT), Sense::hover());
                    let loading = Loading { id: Id::unique("library filter chips"), generation: 0 };
                    skeleton::paint(ui, rect, tokens::RADIUS_LARGE.into(), loading);
                } else if self::chip(ui, chip).clicked() {
                    dropped = Some(chip.field);
                }
            }
            cleared = chips.len() >= 2 && clear_all(ui).clicked();
        });
        row.response.rect
    });
    let used = if let Some(tools) = tools {
        let row = Rect::from_min_size(band.min, vec2(band.width(), HEIGHT));
        tools::show(ui, row, page, &tools);
        used.union(row)
    } else {
        used
    };
    if cleared {
        page.filter.clear();
    } else if let Some(field) = dropped {
        page.filter.drop_field(field);
    }
    if cleared || dropped.is_some() {
        page.derive();
    }
    Rect::from_min_max(pos2(wall.left(), used.bottom().min(wall.bottom())), wall.max)
}

/// One chip; the response of its remove button.
fn chip(ui: &mut Ui, chip: &Chip) -> Response {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Chip.font();
    let prefix = (!chip.prefix.is_empty())
        .then(|| text::line(ui, chip.prefix, font.clone(), palette.text_secondary, f32::INFINITY));
    let value = text::line(ui, &chip.value, font, palette.text_primary, VALUE_MAX);
    let prefix_width = prefix.as_ref().map_or(0.0, |prefix| prefix.size().x + PREFIX_GAP);
    let width = LEFT + prefix_width + value.size().x + REMOVE_GAP + REMOVE + RIGHT;
    let (rect, body) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());
    body.widget_info(|| {
        let name = if chip.prefix.is_empty() {
            chip.value.clone()
        } else {
            format!("{} {}", chip.prefix, chip.value)
        };
        WidgetInfo::labeled(Role::Label, true, name)
    });
    let button = Rect::from_center_size(
        pos2(rect.right() - RIGHT - REMOVE / 2.0, rect.center().y),
        Vec2::splat(REMOVE),
    );
    let remove = ui.interact(button, body.id.with("remove"), Sense::click());
    remove.widget_info(|| WidgetInfo::labeled(Role::Button, true, &chip.remove));
    let is_cut = value.elided;
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, tokens::RADIUS_LARGE, palette.control);
        let mut left = rect.left() + LEFT;
        let top = |height: f32| rect.center().y - height / 2.0;
        if let Some(prefix) = prefix {
            let at = pos2(left, top(prefix.size().y));
            left += prefix.size().x + PREFIX_GAP;
            ui.painter().galley(at, prefix, palette.text_secondary);
        }
        ui.painter().galley(pos2(left, top(value.size().y)), value, palette.text_primary);
        let lit = row::state_fill(ui, &remove, Color32::TRANSPARENT);
        ui.painter().rect_filled(button, tokens::RADIUS_PILL, lit);
        glyph::paint(ui, icons::X, button.center(), CROSS, palette.text_secondary);
        focus::ring_round(ui, &remove, button);
    }
    if is_cut {
        body.on_hover_text(&chip.value);
    }
    remove.on_hover_text(&chip.remove)
}

/// Clear all: quiet words after the chips.
fn clear_all(ui: &mut Ui) -> Response {
    let palette = theme::palette(ui.ctx());
    let ink = palette.text_secondary;
    let words = text::line(ui, t!("filters.clear_all"), TypeRole::Chip.font(), ink, f32::INFINITY);
    let size = vec2(words.size().x + 2.0 * CLEAR_PAD, HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, t!("filters.clear_all")));
    if ui.is_rect_visible(rect) {
        let fill = row::state_fill(ui, &response, Color32::TRANSPARENT);
        ui.painter().rect_filled(rect, tokens::RADIUS_LARGE, fill);
        ui.painter().galley(rect.center() - words.size() / 2.0, words, ink);
        focus::ring_round(ui, &response, rect);
    }
    response
}
