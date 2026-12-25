//! The bar of a restart that waits (`logic::live`): while games run and the user changed a setting
//! that restarts the replay buffer of one of them, the change is not saved yet. The bar stands at
//! the foot of every settings page until the user decides: it says what Apply does, in one line,
//! and holds Undo and Apply. It takes the page's last [`HEIGHT`] pixels, so no row moves when it
//! comes or goes; the rows the change touched say "Restarts the replay buffer" themselves. A higher
//! bitrate waits the same way, and the bar then says "may restart" (`logic::live`). A sentence too
//! long for the bar is cut and shown whole on hover.

use bsp_i18n::{Text, t, text};
use egui::accesskit::Role;
use egui::{Align, Layout, Rect, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;

use crate::logic::live::Hold;
use crate::logic::words::all_of;
use crate::page::SettingsPage;

/// The bar's height (our own number: a button and 12 px above and below it).
pub(crate) const HEIGHT: f32 = tokens::ROW_CONTROL + 2.0 * tokens::SPACE_M;
pub(crate) const APPLY: Text = text!("hold.apply");
pub(crate) const UNDO: Text = text!("button.undo");

/// The bar's place at the foot of `room`.
pub(crate) fn rect(room: Rect) -> Rect {
    Rect::from_min_max(pos2(room.left(), room.bottom() - HEIGHT), room.max)
}

/// What Apply does, for the games whose buffers it restarts (`logic::live`, The games): the
/// one-game sentence, its plural, or both clauses when one buffer restarts for sure and another
/// only may.
pub(crate) fn words(page: &SettingsPage) -> String {
    let (sure, may) = (named(page, Hold::Restarts), named(page, Hold::MayRestart));
    match (sure.len(), may.len()) {
        (0, 0) => t!("hold.unnamed").to_owned(),
        (count, 0) => t!("hold.restarts", count, games = all_of(&sure)),
        (0, count) => t!("hold.may", count, games = all_of(&may)),
        (sure_count, may_count) => {
            t!("hold.both", sure_count, sure = all_of(&sure), may_count, may = all_of(&may))
        }
    }
}

/// The short form of [`words`] for the quick settings' narrow bar: "Restarts the replay buffer
/// of CS2", "May restart the replay buffers of A and B", or both clauses.
pub(crate) fn short_words(page: &SettingsPage) -> String {
    let (sure, may) = (named(page, Hold::Restarts), named(page, Hold::MayRestart));
    match (sure.len(), may.len()) {
        (0, 0) => t!("hold.short.unnamed").to_owned(),
        (count, 0) => t!("hold.short.restarts", count, games = all_of(&sure)),
        (0, count) => t!("hold.short.may", count, games = all_of(&may)),
        (sure_count, may_count) => {
            t!("hold.short.both", sure_count, sure = all_of(&sure), may_count, may = all_of(&may))
        }
    }
}

/// The names of the games Apply does `hold` to, the holder first.
fn named(page: &SettingsPage, hold: Hold) -> Vec<&str> {
    page.live
        .held_games()
        .iter()
        .filter(|(_, held)| *held == hold)
        .map(|(game, _)| {
            page.texts.tile(game).map_or(game.as_str(), |tile| tile.game.name.as_str())
        })
        .collect()
}

/// Draws the bar in `rect` (module doc).
pub(crate) fn show(ui: &mut Ui, page: &mut SettingsPage, rect: Rect, now: f64) {
    let palette = theme::palette(ui.ctx());
    ui.painter().rect_filled(rect, 0, palette.panel);
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, palette.line));
    // The page's own inset at the sides.
    let inner = rect.shrink2(vec2(f32::from(super::PAD_SIDE), 0.0));
    let mut row =
        ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
    row.spacing_mut().item_spacing.x = tokens::SPACE_S;
    let apply = Button::primary(APPLY.get()).show(&mut row).clicked();
    let undo = Button::secondary(UNDO.get()).show(&mut row).clicked();
    let sentence = words(page);
    let left = inner.left() + tokens::ICON + tokens::SPACE_S;
    let room = (inner.right() - row.min_rect().width() - tokens::SPACE_L - left).max(0.0);
    let galley = text::line(ui, &sentence, TypeRole::Body.font(), palette.text_primary, room);
    let is_cut = galley.elided;
    let at = pos2(left, rect.center().y - galley.size().y / 2.0);
    let id = ui.make_persistent_id("ui-settings hold words");
    let response = ui.interact(Rect::from_min_size(at, galley.size()), id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &sentence));
    let center = pos2(inner.left() + tokens::ICON / 2.0, rect.center().y);
    ui_widgets::glyph::paint(ui, icons::WARNING, center, tokens::ICON, palette.warning);
    ui.painter().galley(at, galley, palette.text_primary);
    if is_cut {
        response.on_hover_text(&sentence);
    }
    if apply {
        page.apply_held(now);
    } else if undo {
        page.undo_held();
    }
}
