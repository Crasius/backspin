//! The popover's tiles (module doc of `super`, Tiles): one per running game, the switched-off
//! game's with an empty ring, then the Add tile; the quiet line in the tiles' place without a
//! game.

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Color32, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{Palette, icons};
use ui_widgets::{focus, glyph};

use super::super::{Asked, Facts, Tile, TileState};
use super::{
    ADD_GAME, ART_RATIO, PART_GAP, PER_LINE, RECOGNIZED_OFF, RING, ROW_PAD, TILE_GAP, id, tile_size,
};

/// The tiles in `rect` (module doc), or the quiet line beside the Add tile; the tile clicked.
pub(super) fn tiles_ui(ui: &Ui, rect: Rect, facts: &Facts, palette: &Palette) -> Option<Asked> {
    let size = tile_size(rect.width() + 2.0 * ROW_PAD);
    let place = |index: usize| {
        #[expect(clippy::cast_precision_loss, reason = "a handful of tiles")]
        let (line, column) = ((index / PER_LINE) as f32, (index % PER_LINE) as f32);
        let at = pos2(
            rect.left() + column * (size.x + TILE_GAP),
            rect.top() + line * (size.y + TILE_GAP),
        );
        Rect::from_min_size(at, size)
    };
    let mut asked = None;
    for (index, tile) in facts.tiles.iter().enumerate() {
        if tile_ui(ui, place(index), tile, palette).clicked() && !tile.is_picked {
            asked = Some(Asked::Pick(tile.game.clone()));
        }
    }
    let last = facts.tiles.len();
    if facts.tiles.is_empty() {
        let room = Rect::from_min_max(
            rect.min,
            pos2(place(PER_LINE - 1).left() - TILE_GAP, rect.top() + size.y),
        );
        let ink = palette.text_secondary;
        let words = text::line(ui, facts.quiet, TypeRole::Body.font(), ink, room.width());
        let at = pos2(room.left(), room.center().y - words.size().y / 2.0);
        let line =
            ui.interact(Rect::from_min_size(at, words.size()), id().with("quiet"), Sense::hover());
        line.widget_info(|| WidgetInfo::labeled(Role::Label, true, facts.quiet));
        ui.painter().galley(at, words, ink);
    }
    let add = if facts.tiles.is_empty() { place(PER_LINE - 1) } else { place(last) };
    if add_tile(ui, add, palette).clicked() {
        asked = Some(Asked::AddGame);
    }
    asked
}

/// One running game's tile (module doc).
fn tile_ui(ui: &Ui, rect: Rect, tile: &Tile, palette: &Palette) -> Response {
    let response = ui.interact(rect, id().with(("tile", tile.game.as_str())), Sense::click());
    let state = match tile.state {
        TileState::Off => RECOGNIZED_OFF.get(),
        TileState::Front { buffering: true } => t!("quick.tile.front_on"),
        TileState::Front { buffering: false } => t!("quick.tile.front_off"),
        TileState::Behind { buffering: true } => t!("quick.tile.behind_on"),
        TileState::Behind { buffering: false } => t!("quick.tile.behind_off"),
    };
    let name = format!("{}, {state}", tile.name);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, true, &name);
        info.selected = Some(tile.is_picked);
        info
    });
    let corner = tokens::RADIUS_SMALL;
    let fill = ui_widgets::layout::row::state_fill(ui, &response, palette.raise);
    ui.painter().rect_filled(rect, corner, fill);
    let art = Rect::from_min_size(rect.min, vec2(rect.width(), rect.width() * ART_RATIO));
    let top_corners = egui::CornerRadius { nw: corner, ne: corner, sw: 0, se: 0 };
    if let Some(texture) = &tile.art {
        egui::Image::new((texture.id(), art.size())).corner_radius(top_corners).paint_at(ui, art);
    } else {
        // The name stands in the strip below; the picture's place holds the game's sign.
        glyph::paint(
            ui,
            icons::GAME_CONTROLLER,
            art.center(),
            tokens::ICON_LARGE,
            palette.text_faint,
        );
    }
    let strip = Rect::from_min_max(pos2(rect.left(), art.bottom()), rect.max);
    let dot = pos2(strip.left() + PART_GAP + tokens::STATUS_DOT / 2.0, strip.center().y);
    match tile.state {
        TileState::Off => {
            let ring = Stroke::new(1.0, palette.text_faint);
            ui.painter().circle_stroke(dot, tokens::STATUS_DOT / 2.0 - 0.5, ring);
        }
        TileState::Front { buffering } | TileState::Behind { buffering } => {
            let color = if buffering { palette.success } else { palette.text_faint };
            ui.painter().circle_filled(dot, tokens::STATUS_DOT / 2.0, color);
        }
    }
    let ink = if tile.is_picked { palette.text_primary } else { palette.text_secondary };
    let left = dot.x + tokens::STATUS_DOT / 2.0 + tokens::GAP_6;
    let words =
        text::line(ui, &tile.name, TypeRole::Small.font(), ink, strip.right() - PART_GAP - left);
    let is_cut = words.elided;
    ui.painter().galley(pos2(left, strip.center().y - words.size().y / 2.0), words, ink);
    let edge = if tile.is_picked {
        (Stroke::new(RING, palette.text_primary), StrokeKind::Outside)
    } else {
        (Stroke::new(1.0, palette.line), StrokeKind::Inside)
    };
    ui.painter().rect_stroke(rect, corner, edge.0, edge.1);
    focus::ring_control(ui, &response, rect);
    let is_off = tile.state == TileState::Off;
    if is_cut || is_off { response.on_hover_text(name) } else { response }
}

/// The Add tile: the plus over the dialog's title.
fn add_tile(ui: &Ui, rect: Rect, palette: &Palette) -> Response {
    let response = ui.interact(rect, id().with("add"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, ADD_GAME.get()));
    let corner = tokens::RADIUS_SMALL;
    let fill = ui_widgets::layout::row::state_fill(ui, &response, Color32::TRANSPARENT);
    ui.painter().rect_filled(rect, corner, fill);
    ui.painter().rect_stroke(
        rect,
        corner,
        Stroke::new(1.0, palette.line_strong),
        StrokeKind::Inside,
    );
    let ink = palette.text_secondary;
    let words =
        text::line(ui, ADD_GAME.get(), TypeRole::Small.font(), ink, rect.width() - 2.0 * PART_GAP);
    let height = tokens::ICON + tokens::SPACE_XS + words.size().y;
    let top = rect.center().y - height / 2.0;
    glyph::paint(
        ui,
        icons::PLUS,
        pos2(rect.center().x, top + tokens::ICON / 2.0),
        tokens::ICON,
        ink,
    );
    let at = pos2(rect.center().x - words.size().x / 2.0, top + tokens::ICON + tokens::SPACE_XS);
    ui.painter().galley(at, words, ink);
    focus::ring_control(ui, &response, rect);
    response
}
