//! The overlay page's head, one line: the way back, "Overlay for" and the scope list, whether that look follows
//! another one, Undo and Redo ([`super`], The page). At the look of all games a quiet sentence says which games do
//! not take it ([`Keep`]).

use bsp_i18n::{Language, Text, language, t, text};
use bsp_model::clip::InputOverlay;
use bsp_model::game::GameId;
use bsp_model::settings::OverlaySettings;
use egui::accesskit::Role;
use egui::{Align, Id, Layout, Rect, Sense, Ui, WidgetInfo, pos2};
use ui_overlay::whose::{self, Line};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::dropdown;

use super::Asked;
use crate::page::SettingsPage;
use crate::texts::Texts;
use crate::ui::controls;

pub(crate) const OVERLAY_FOR: Text = text!("overlay.for");
pub(crate) const ALL_GAMES: Text = text!("overlay.all_games");
pub(crate) const UNDO: Text = text!("button.undo");
pub(crate) const REDO: Text = text!("button.redo");
/// A game's line while it follows all games, and its reset's name.
const FOLLOWS_ALL: Text = text!("overlay.follows");
pub(crate) const RESET_GAME: Text = text!("overlay.reset_game");

/// "Counter-Strike 2 keeps its own look.", written when the games or the language in use change.
#[derive(Default)]
pub(super) struct Keep {
    games: Vec<GameId>,
    language: Option<&'static Language>,
    words: Option<String>,
}

impl Keep {
    /// Takes the games with a look of their own as `overlay` has them.
    pub(super) fn follow(&mut self, overlay: &OverlaySettings, texts: &Texts) {
        let language = Some(language());
        if self.language == language && overlay.games.keys().eq(&self.games) {
            return;
        }
        self.games = overlay.games.keys().cloned().collect();
        self.language = language;
        let names: Vec<_> = self.games.iter().map(|game| texts.name(game).to_owned()).collect();
        self.words = whose::keep(&names);
    }
}

/// The words of a scope in the list: "All games" or its game's name.
fn scope_words<'a>(scope: Option<&GameId>, name: &'a str) -> &'a str {
    if scope.is_some() { name } else { ALL_GAMES.get() }
}

/// The head in `rect` (module doc): the way back, "Overlay for" and the scope list, the line, Undo
/// and Redo; what the user asked of it.
pub(super) fn show(ui: &mut Ui, page: &SettingsPage, rect: Rect, is_new: bool) -> Option<Asked> {
    let palette = theme::palette(ui.ctx());
    let board = &page.view.overlay;
    let mut asked = None;
    let back = controls::back_link(ui, rect, board.back.words(), "ui-settings overlay back");
    if is_new {
        back.request_focus();
    }
    if back.clicked() {
        asked = Some(Asked::Back);
    }
    let mut left = back.rect.right() + tokens::SPACE_XL;
    let label = text::line(
        ui,
        OVERLAY_FOR.get(),
        TypeRole::Label.font(),
        palette.text_primary,
        f32::INFINITY,
    );
    let label_width = label.size().x;
    ui.painter().galley(
        pos2(left, rect.center().y - label.size().y / 2.0),
        label,
        palette.text_primary,
    );
    left += label_width + tokens::SPACE_S;

    let options: Vec<&str> =
        board.scopes.iter().map(|(scope, name)| scope_words(scope.as_ref(), name)).collect();
    let mut chosen = board.scopes.iter().position(|(scope, _)| *scope == board.game).unwrap_or(0);
    let list = Rect::from_min_max(pos2(left, rect.top()), pos2(rect.right(), rect.bottom()));
    let (picked, list_right) = ui_widgets::within(ui, list, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let picked = dropdown::choose(
                ui,
                dropdown::Look::Header,
                &options,
                &mut chosen,
                OVERLAY_FOR.get(),
            );
            (picked, ui.min_rect().right())
        })
        .inner
    });
    if picked && let Some((scope, _)) = board.scopes.get(chosen) {
        asked = Some(Asked::Scope(scope.clone()));
    }

    let undo = Button::subtle(UNDO.get()).head();
    let redo = Button::subtle(REDO.get()).head();
    let buttons = undo.width(ui) + redo.width(ui) + tokens::SPACE_XS;
    let line_rect = Rect::from_min_max(
        pos2(list_right + tokens::SPACE_L, rect.top()),
        pos2(rect.right() - buttons - tokens::SPACE_L, rect.bottom()),
    );
    let line = scope_line(page);
    if whose::line(ui, line_rect, line) {
        asked = Some(Asked::Reset);
    }
    if let (None, Some(words)) = (&board.game, &board.keep.words) {
        let left = line_rect.left() + whose::width(ui, line) + tokens::SPACE_L;
        keepers(ui, line_rect.with_min_x(left), words);
    }

    let ends = Rect::from_min_max(pos2(rect.right() - buttons, rect.top()), rect.max);
    let (can_undo, can_redo) = (board.history.can_undo(), board.history.can_redo());
    ui_widgets::within(ui, ends, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = tokens::SPACE_XS;
            let undone =
                ui.add_enabled_ui(can_undo, |ui| undo.tooltip(t!("overlay.undo_tip")).show(ui));
            let redone =
                ui.add_enabled_ui(can_redo, |ui| redo.tooltip(t!("overlay.redo_tip")).show(ui));
            if undone.inner.clicked() {
                asked = Some(Asked::Undo);
            } else if redone.inner.clicked() {
                asked = Some(Asked::Redo);
            }
        });
    });
    asked
}

/// `words` of [`Keep`] in `room`, whole in its tooltip where it is cut; nothing where no word of it fits.
fn keepers(ui: &mut Ui, room: Rect, words: &str) {
    if room.width() < tokens::HEADER_HEIGHT {
        return;
    }
    let ink = theme::palette(ui.ctx()).text_secondary;
    let galley = text::line(ui, words, TypeRole::Small.font(), ink, room.width());
    let is_cut = galley.elided;
    let at = pos2(room.left(), room.center().y - galley.size().y / 2.0);
    let label = Rect::from_min_size(at, galley.size());
    let told = ui.interact(label, Id::unique("overlay keepers"), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(at, galley, ink);
    if is_cut {
        told.on_hover_text(words);
    }
}

/// Whose overlay the page shows, beside the scope list.
fn scope_line(page: &SettingsPage) -> Line<'static> {
    let overlay = &page.draft.overlay;
    match &page.view.overlay.game {
        Some(game) if overlay.game_has_own(game) => {
            Line::Own { reset: t!("button.reset"), name: RESET_GAME.get() }
        }
        Some(_) => Line::Follows(FOLLOWS_ALL.get()),
        None if overlay.defaults != InputOverlay::default() => {
            Line::Own { reset: t!("button.reset"), name: whose::RESET_BUILT_IN.get() }
        }
        None => Line::BuiltIn,
    }
}
