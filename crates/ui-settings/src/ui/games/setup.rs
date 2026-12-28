//! The setup's Games page (`crate::ui::bind::setup`): first the games that need one step of the user
//! before their auto clips work, as the gallery's own tiles with Set up; then every other game of the
//! gallery, which need nothing, as small pictures, and "Add a game" ([`super::add`]).
//!
//! A press on a game opens its own page, which the shell shows in the setup's frame
//! (`crate::quick::is_game_open`), so nobody leaves for Settings. Set up does what the gallery's does,
//! and the page stays. A game that also needs a launch option
//! says so under the tiles, with a button that copies it.

use bsp_i18n::t;
use bsp_model::game::GameId;
use egui::accesskit::Role;
use egui::{CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::panel;

use super::{ART_RATIO, CORNER, FOOTER, Pressed, add_tile, picture, tile_ui, tile_width};
use crate::page::SettingsPage;
use crate::ui::COLUMN_GAP;
use crate::ui::game::Tab;

/// The set-up tiles' widest, and the small pictures' least, before a line holds one fewer.
const TILE_MOST: f32 = 320.0;
const SMALL_MIN: f32 = 150.0;
const SMALL_GAP: f32 = tokens::SPACE_M;
const SMALL_FOOTER: f32 = 32.0;

pub(crate) fn show(ui: &mut Ui, page: &mut SettingsPage, now: f64) {
    let games = |pushes: bool| -> Vec<GameId> {
        let of = |id: &GameId| page.texts.game(id).is_some_and(|game| game.sends_to_port) == pushes;
        page.texts.tiles.iter().map(|tile| tile.game.id.clone()).filter(of).collect()
    };
    let (steps, ready) = (games(true), games(false));
    let width = ui.available_width();

    panel::group_title(ui, t!("setup.one_step"));
    let tile = tile_width(width, 2, COLUMN_GAP).min(TILE_MOST);
    let size = vec2(tile, (tile - 2.0) * ART_RATIO + 1.0 + FOOTER + 2.0);
    let top = ui.cursor().min;
    for (index, game) in steps.iter().enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "0 or 1")]
        let at = pos2(top.x + (index % 2) as f32 * (tile + COLUMN_GAP), top.y);
        // The page stays after Set up, which shows on the tile that it is done.
        if tile_ui(ui, page, game, Rect::from_min_size(at, size), now) == Some(Pressed::Tile) {
            page.view.open_game(game, Tab::AutoClips);
        }
    }
    ui.advance_cursor_after_rect(Rect::from_min_size(top, vec2(width, size.y)));
    for game in &steps {
        launch_option(ui, page, game);
    }

    ui.add_space(tokens::SPACE_XL);
    panel::group_title(ui, t!("setup.ready"));
    let per_line = (1..=5).rev().find(|n| tile_width(width, *n, SMALL_GAP) >= SMALL_MIN);
    let per_line = per_line.unwrap_or(1);
    let tile = tile_width(width, per_line, SMALL_GAP);
    let size = vec2(tile, (tile - 2.0) * ART_RATIO + 1.0 + SMALL_FOOTER + 2.0);
    let top = ui.cursor().min;
    let mut end = top.y;
    for (index, game) in ready.iter().map(Some).chain([None]).enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "a handful of tiles")]
        let (line, column) = ((index / per_line) as f32, (index % per_line) as f32);
        let at = top + vec2(column * (size.x + SMALL_GAP), line * (size.y + SMALL_GAP));
        let place = Rect::from_min_size(at, size);
        match game {
            Some(game) if small(ui, page, game, place) => {
                page.view.open_game(game, Tab::AutoClips);
            }
            None if add_tile(ui, place) => super::add::open(page, ui.ctx()),
            _ => {}
        }
        end = end.max(place.bottom());
    }
    ui.advance_cursor_after_rect(Rect::from_min_max(top, pos2(top.x + width, end)));
}

/// The step `game` still asks for once it is set up, if any: its launch option.
fn launch_option(ui: &mut Ui, page: &SettingsPage, game: &GameId) {
    let Some(text) = page.texts.game(game).filter(|text| text.on) else { return };
    let gsi = bsp_games::by_id(game).and_then(|game| game.gsi.as_ref());
    let (Some(words), Some(option)) = (&text.setup, gsi.and_then(|gsi| gsi.launch_option)) else {
        return;
    };
    ui.add_space(tokens::SPACE_M);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = tokens::SPACE_M;
        let ink = theme::palette(ui.ctx()).text_primary;
        let words = egui::RichText::new(words).font(TypeRole::Body.font()).color(ink);
        ui.label(words);
        if Button::secondary(t!("button.copy")).with_icon(icons::COPY).show(ui).clicked() {
            ui.ctx().copy_text(option.to_owned());
        }
    });
}

/// A game that needs nothing: its picture over its name; whether it was pressed.
fn small(ui: &mut Ui, page: &mut SettingsPage, game: &GameId, place: Rect) -> bool {
    let Some(tile) = page.texts.tile(game).cloned() else { return false };
    let palette = theme::palette(ui.ctx());
    let id = ui.make_persistent_id(("ui-settings setup game", game.as_str()));
    let response = ui.interact(place, id, Sense::click());
    let name = tile.game.name.as_str();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let fill = ui_widgets::layout::row::state_fill(ui, &response, palette.panel);
    ui.painter().rect_filled(place, CORNER, fill);
    let inside = place.width() - 2.0;
    let art = Rect::from_min_size(place.min + vec2(1.0, 1.0), vec2(inside, inside * ART_RATIO));
    picture(ui, page, &tile, art);
    let font = TypeRole::Small.font();
    let room = inside - 2.0 * tokens::SPACE_S;
    let galley = text::line(ui, name, font, palette.text_primary, room);
    let y = f32::midpoint(art.bottom(), place.bottom()) - galley.size().y / 2.0;
    let is_cut = galley.elided;
    ui.painter().galley(
        pos2(place.left() + tokens::SPACE_S + 1.0, y),
        galley,
        palette.text_primary,
    );
    let edge = Stroke::new(1.0, palette.line);
    ui.painter().rect_stroke(place, CornerRadius::same(CORNER), edge, StrokeKind::Inside);
    ui_widgets::focus::ring_control(ui, &response, place);
    let response = if is_cut { response.on_hover_text(name) } else { response };
    response.clicked()
}
