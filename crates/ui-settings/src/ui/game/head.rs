//! A game page's head (`super`'s module doc): in the page head (`ui_widgets::layout::panel`) the
//! way back to the gallery, the page's tabs and the shown tab's actions, every one a head control
//! on the head's middle line. Where the window leaves the tabs no room beside the way back and the
//! widest actions, they stand at the top of the page under the head ([`tabs_below`]).

use bsp_i18n::{Text, t, text};
use bsp_model::game::GameId;
use egui::{Rect, Sense, Ui, UiBuilder, pos2, vec2};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::buttons::{Button, width_of};
use ui_widgets::controls::{dropdown, tabs};

use super::Tab;
use crate::logic::fields::Field;
use crate::logic::lists::Choices;
use crate::logic::rules;
use crate::page::SettingsPage;
use crate::save::When;
use crate::texts::Tile;
use crate::ui::controls;

/// "Use the defaults again" and what it reads for a game only its entry keeps on the gallery.
pub(crate) const USE_DEFAULTS: Text = text!("game.use_defaults");
pub(crate) const REMOVE: Text = text!("game.remove_from_list");
const COPY_RULES: Text = text!("row.copy_rules");
const RESET_RULES: Text = text!("row.reset_rules");
/// Between the way back, the tabs and the actions (our own number).
const GAP: f32 = tokens::SPACE_XL;

/// The head's row (module doc) in `ui`, the page head's row: the way back, the tabs where they
/// fit, and the shown tab's actions at the right end.
pub(crate) fn show(
    ui: &mut Ui,
    page: &mut SettingsPage,
    tile: &Tile,
    (tabs, tab): (&[Tab], Tab),
    now: f64,
) {
    let rect = ui.max_rect();
    let back = back_link(ui, page, rect);
    // The tabs stand beside the way back while the widest actions of this game's tabs fit after
    // them, so a change of tab never moves the tabs.
    let labels: Vec<&str> = tabs.iter().map(|tab| tab.label(page)).collect();
    let tabs_width = tabs::tabs_width(ui, &labels);
    let needed = back.width() + GAP + tabs_width + GAP + actions_width(ui, page, tile, tabs);
    let wide = needed <= rect.width();
    page.view.tabs_below = !wide;
    if wide {
        // The tab row is taller than the head's controls and centred on the same line.
        let at = pos2(back.right() + GAP, rect.center().y - tabs::TAB_HEIGHT / 2.0);
        let place = Rect::from_min_size(at, vec2(tabs_width, tabs::TAB_HEIGHT));
        let mut row = ui.new_child(UiBuilder::new().max_rect(place));
        tab_row(&mut row, page, tabs, tab);
    }
    let mut row = ui.new_child(
        UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    row.spacing_mut().item_spacing.x = tokens::SPACE_S;
    if tab == Tab::AutoClips {
        rule_actions(&mut row, page, &tile.game.id, rect.width(), now);
    } else if !matches!(tab, Tab::Own(_)) {
        own_actions(&mut row, page, tile, now);
    }
}

/// The row of a page an add-on has in the place of the game's: the way back.
pub(crate) fn back_alone(ui: &Ui, page: &mut SettingsPage) {
    back_link(ui, page, ui.max_rect());
}

/// The tabs at the top of the page while the head has no room for them (module doc); true when
/// they stand there.
pub(crate) fn tabs_below(ui: &mut Ui, page: &mut SettingsPage, (tabs, tab): (&[Tab], Tab)) -> bool {
    if page.view.tabs_below {
        tab_row(ui, page, tabs, tab);
    }
    page.view.tabs_below
}

/// The room the widest actions of `tabs` take at the head's right end.
fn actions_width(ui: &Ui, page: &SettingsPage, tile: &Tile, tabs: &[Tab]) -> f32 {
    let own = width_of(ui, USE_DEFAULTS.get(), false).max(width_of(ui, REMOVE.get(), false));
    if !tabs.contains(&Tab::AutoClips) {
        return own;
    }
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Body.font();
    let label =
        text::line(ui, COPY_RULES.get(), font, palette.text_secondary, f32::INFINITY).size().x;
    let first = others(page, &tile.game.id).into_iter().next().map(|(_, name)| name);
    let list = dropdown::header_width(ui, first.as_deref().unwrap_or_default());
    let rules = width_of(ui, RESET_RULES.get(), false)
        + tokens::SPACE_S
        + list
        + tokens::SPACE_S
        + tokens::SPACE_XS
        + tokens::SPACE_S
        + label;
    own.max(rules)
}

/// The page's tabs; a click shows another.
fn tab_row(ui: &mut Ui, page: &mut SettingsPage, tabs: &[Tab], tab: Tab) {
    let labels: Vec<&str> = tabs.iter().map(|tab| tab.label(page)).collect();
    let mut selected = tabs.iter().position(|other| *other == tab).unwrap_or(0);
    let id = ui.make_persistent_id("ui-settings game tabs");
    if tabs::tabs(ui, id, &labels, &mut selected)
        && let Some(chosen) = tabs.get(selected)
    {
        page.view.tab = *chosen;
    }
}

/// Recording's and Audio's action (module doc): the game's entry goes, with all its own values.
fn own_actions(row: &mut Ui, page: &mut SettingsPage, tile: &Tile, now: f64) {
    let game = &tile.game.id;
    let has_own = page.draft.per_game.get(game).is_some_and(|own| !own.is_empty());
    let (label, enabled) = if tile.game.is_kept_by_entry() {
        (REMOVE.get(), true)
    } else {
        (USE_DEFAULTS.get(), has_own)
    };
    let pressed =
        row.add_enabled_ui(enabled, |ui| Button::secondary(label).head().show(ui).clicked()).inner;
    if pressed {
        page.draft.per_game.remove(game);
        page.commit(Field::GameRules, When::Now, now);
    }
}

/// "Games" with its chevron at the left of the head `rect`; its place.
fn back_link(ui: &Ui, page: &mut SettingsPage, rect: Rect) -> Rect {
    let response = controls::back_link(ui, rect, t!("page.games"), "ui-settings game back");
    if response.clicked() {
        page.view.game = None;
    }
    response.rect
}

/// The other games of the gallery, whose rules Copy rules from offers.
fn others(page: &SettingsPage, game: &GameId) -> Vec<(GameId, String)> {
    page.texts
        .games
        .iter()
        .filter(|text| text.game.id != *game)
        .map(|text| (text.game.id.clone(), text.game.name.clone()))
        .collect()
}

/// The Auto clips tab's actions, from the right: Reset to defaults and Copy rules from. `width`
/// is the head's.
fn rule_actions(row: &mut Ui, page: &mut SettingsPage, game: &GameId, width: f32, now: f64) {
    let palette = theme::palette(row.ctx());
    let own = page.draft.auto_clips.has_own_rules(game);
    let reset = row
        .add_enabled_ui(own, |ui| Button::secondary(RESET_RULES.get()).head().show(ui).clicked())
        .inner;
    let others = others(page, game);
    let choices = Choices {
        current: others.first().map(|(_, name)| name.clone()).unwrap_or_default(),
        entries: others.iter().map(|(_, name)| (name.clone(), "")).collect(),
        selected: None,
    };
    let response = dropdown::header_dropdown(row, &choices.current, COPY_RULES.get());
    row.add_space(tokens::SPACE_XS);
    let galley =
        text::line(row, COPY_RULES.get(), TypeRole::Body.font(), palette.text_secondary, width);
    let (slot, _) = row.allocate_exact_size(galley.size(), Sense::hover());
    let label = controls::words(
        row,
        ("copy rules", COPY_RULES.get()),
        slot.min,
        (TypeRole::Body.font(), palette.text_secondary),
    );
    let copy = copy_list(row, &response.labelled_by(label), &choices);
    if reset {
        page.draft.auto_clips.reset_rules(game);
        page.commit(Field::GameRules, When::Now, now);
    }
    if let Some((from, _)) = copy.and_then(|at| others.get(at)) {
        rules::copy(&mut page.draft.auto_clips, from, game);
        page.commit(Field::GameRules, When::Now, now);
    }
}

/// The list of the other games under Copy rules from; the one picked.
fn copy_list(ui: &Ui, owner: &egui::Response, choices: &Choices) -> Option<usize> {
    use ui_widgets::controls::menu::{self, Entry};
    if owner.clicked() {
        menu::toggle_below(ui, owner);
    }
    if !menu::is_open(ui, owner) {
        return None;
    }
    let entries: Vec<Entry<'_>> =
        choices.entries.iter().map(|(name, _)| Entry::item(name)).collect();
    menu::context_menu(ui, owner, entries)
}
