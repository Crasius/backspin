//! The input rows: what the recorder stores of the user's mouse and keys, and how the input overlay
//! looks on the clips without a look of their own.
//!
//! - **Record input** is one switch for the mouse and the keys. The recorder stores them beside
//!   each clip, only while the game is in front, and no key while the user types.
//! - **Keys to record** says how many keys the capture set holds beside Edit, which opens a
//!   drawing of the board (`ui_widgets::controls::keyboard`): a click on a key takes it into
//!   the set or out of it. "Left hand" puts the default set back, "None" records the mouse
//!   alone. Every click saves at once, so there is nothing to cancel; Done, Escape and a click
//!   beside the dialog close it.
//! - **Record press depth** is off, with its reason in the hint's place, while input is not
//!   recorded. Its hint is what the recorder found (`crate::page::SettingsPage::keyboards`).
//! - **Input overlay**: the layer's switch and each part's look and switch, of the default for all
//!   games; on a game's page of that game's overlay, which is its own from the first change there
//!   or from "Own look for this game" and follows the default again when that switch goes off. A
//!   look of the user's own values reads "Custom". Places, sizes, single values and the own caps
//!   are set in the overlay editor (`super::overlay`), or on a clip in the editor, whose "Look of"
//!   writes the same overlays.
//! - On a game's page the three recording rows are the game's own rows like every other
//!   (`super`), and the board edits the game's keys.

use bsp_input::keys::{self, KeyNames, Layout};
use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::{
    Cap, CapKey, KeySet, KeysPreset, KeysStyle, MousePreset, MouseStyle,
};
use bsp_model::game::GameId;
use egui::{Id, Ui};
use ui_theme::theme::{self, tokens};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::keyboard::{self, BoardKey};
use ui_widgets::controls::toggles;
use ui_widgets::layout::dialog;

use super::switch;
use crate::logic::fields::Field;
use crate::logic::lists::Choices;
use crate::page::{Page, SettingsPage};
use crate::save::When;
use crate::ui::about::activity::Dialog;
use crate::ui::controls;
use crate::ui::table::RowId;

/// The dialog's width, which is the drawing's (as the Sharper regions board's).
const WIDTH: f32 = 720.0;
pub(crate) const TITLE: &str = "Keys to record";
const SAYS: &str = "Click a key to record it or to leave it out. A key that is not marked is \
                    never stored, and no key is while you type.";
/// The row's button and the dialog's buttons, as screen readers name them.
pub(crate) const EDIT: &str = "Edit the keys to record";
pub(crate) const DONE: &str = "Close the keys to record";
pub(crate) const LEFT_HAND: &str = "Record the left hand's keys";
pub(crate) const NONE: &str = "Record no keys";
/// Why "Record press depth" is off while input is not recorded.
pub(crate) const DEPTH_OFF: &str = "Record input is off.";
/// A look of the user's own values, which only the editor sets.
const CUSTOM: &str = "Custom";

/// The board of the keys to record between frames.
#[derive(Default)]
pub(crate) struct KeysBoard {
    dialog: Dialog,
    /// The game whose keys the board edits; `None` edits the keys of all games.
    game: Option<GameId>,
    /// The drawing's keys in their places, made when the board first opens.
    drawing: Option<Layout>,
}

/// "26 keys" beside Edit; without a key the mouse alone is recorded.
pub(crate) fn count_words(count: usize) -> String {
    match count {
        0 => "Mouse only".to_owned(),
        1 => "1 key".to_owned(),
        count => format!("{count} keys"),
    }
}

/// The control of the input row `id`, as `super::control` says.
pub(super) fn row(
    ui: &mut Ui,
    page: &mut SettingsPage,
    id: RowId,
    (name, label): (&str, Id),
) -> Option<When> {
    match id {
        RowId::Input => switch(ui, &mut page.recording_mut().input, (name, label)),
        RowId::InputKeys => {
            if controls::button(ui, "Edit", EDIT) {
                let game = page.scope().cloned();
                let board = &mut page.view.input_keys;
                board.dialog = Dialog::Opening;
                board.game = game;
            }
            let count = page.recording().input_keys.len();
            let palette = theme::palette(ui.ctx());
            let color = if count == 0 { controls::quiet_dot(ui) } else { palette.accent };
            controls::status(ui, &count_words(count), color).labelled_by(label);
            // The board saves what it changes.
            None
        }
        RowId::InputDepth if !page.recording().input => {
            toggles::switch_disabled(ui, false, name).labelled_by(label);
            None
        }
        RowId::InputDepth => switch(ui, &mut page.recording_mut().input_depth, (name, label)),
        _ => overlay(ui, page, id, (name, label)),
    }
}

/// The overlay the rows show: the game's on its page, else the default for all games.
fn shown(page: &SettingsPage) -> &InputOverlay {
    let overlay = &page.settings().overlay;
    page.scope().map_or(&overlay.defaults, |game| overlay.for_game(game))
}

/// Changes the overlay the rows show; on a game's page it is the game's own from then on.
fn change(page: &mut SettingsPage, change: impl FnOnce(&mut InputOverlay)) -> When {
    let mut overlay = shown(page).clone();
    change(&mut overlay);
    match page.scope().cloned() {
        Some(game) => page.draft.overlay.set_for_game(&game, overlay),
        None => page.draft.overlay.set_for_all(overlay),
    }
    When::Now
}

/// A part's presets as a list, with "Custom" as its words while the look is the user's own.
fn looks(labels: [&str; 3], preset: Option<usize>) -> Choices {
    let current = preset.and_then(|index| labels.get(index)).copied().unwrap_or(CUSTOM);
    Choices {
        current: current.to_owned(),
        entries: labels.iter().map(|label| ((*label).to_owned(), "")).collect(),
        selected: preset,
    }
}

/// The control of the overlay row `id` (module doc, Input overlay).
fn overlay(
    ui: &mut Ui,
    page: &mut SettingsPage,
    id: RowId,
    (name, label): (&str, Id),
) -> Option<When> {
    let width = tokens::PANEL_DROPDOWN_WIDTH;
    match id {
        RowId::OverlayOwn => {
            let game = page.scope()?.clone();
            let mut is_own = page.draft.overlay.game_has_own(&game);
            if !controls::switch(ui, &mut is_own, (name, label)) {
                return None;
            }
            if is_own {
                let default = page.draft.overlay.defaults.clone();
                page.draft.overlay.set_for_game(&game, default);
            } else {
                page.draft.overlay.reset_game(&game);
            }
            Some(When::Now)
        }
        RowId::OverlayOn => {
            let mut is_on = shown(page).on;
            let flipped = controls::switch(ui, &mut is_on, (name, label));
            flipped.then(|| change(page, |overlay| overlay.on = is_on))
        }
        RowId::OverlayMouse => {
            let part = shown(page).mouse;
            let mut is_on = part.on;
            let flipped = controls::switch(ui, &mut is_on, (name, label));
            let presets = MousePreset::ALL;
            let at = presets.iter().position(|preset| MouseStyle::Preset(*preset) == part.style);
            let list = looks(presets.map(MousePreset::label), at);
            let picked = controls::dropdown(ui, &list, (name, label), width);
            if let Some(preset) = picked.and_then(|index| presets.get(index)) {
                let look = MouseStyle::Preset(*preset);
                return Some(change(page, |overlay| overlay.mouse.style = look));
            }
            flipped.then(|| change(page, |overlay| overlay.mouse.on = is_on))
        }
        RowId::OverlayKeys => {
            let part = &shown(page).keys;
            let (mut is_on, style) = (part.on, part.style);
            let flipped = controls::switch(ui, &mut is_on, (name, label));
            let presets = KeysPreset::ALL;
            let at = presets.iter().position(|preset| KeysStyle::Preset(*preset) == style);
            let list = looks(presets.map(KeysPreset::label), at);
            let picked = controls::dropdown(ui, &list, (name, label), width);
            if let Some(preset) = picked.and_then(|index| presets.get(index)) {
                let look = KeysStyle::Preset(*preset);
                return Some(change(page, |overlay| overlay.keys.style = look));
            }
            flipped.then(|| change(page, |overlay| overlay.keys.on = is_on))
        }
        _ => None,
    }
}

/// Draws the board of the keys to record while it stands open (module doc). `which` is the
/// page under it: a game's board stands over that game's page only.
pub(crate) fn show(ui: &Ui, page: &mut SettingsPage, which: Page, now: f64) {
    if page.view.input_keys.dialog == Dialog::Closed {
        return;
    }
    let game = page.view.input_keys.game.clone();
    if game.is_some() && (which != Page::Games || page.view.game != game) {
        page.view.input_keys.dialog = Dialog::Closed;
        return;
    }
    let is_closed = match game {
        Some(_) => page.in_game(|page| draw(ui, page, now)),
        None => draw(ui, page, now),
    };
    page.view.input_keys.dialog = if is_closed { Dialog::Closed } else { Dialog::Open };
}

/// The board's keys in their places: the keys the recorder can place on a cap
/// (`keyboard::board_keys`), named as on a US board.
fn drawing() -> Layout {
    let caps: Vec<Cap> = keyboard::board_keys().map(|key| Cap::of(CapKey::Key(key))).collect();
    keys::arrange(&caps, &[], &KeyNames::default())
}

/// The line under the drawing: how many keys are recorded.
fn summary(set: KeySet) -> String {
    match set.len() {
        0 => "No key is recorded: the mouse alone.".to_owned(),
        1 => "1 key is recorded.".to_owned(),
        count => format!("{count} keys are recorded."),
    }
}

/// The dialog; true when the user closed it.
fn draw(ui: &Ui, page: &mut SettingsPage, now: f64) -> bool {
    let is_new = page.view.input_keys.dialog == Dialog::Opening;
    let before = page.recording().input_keys;
    let modal = dialog::show(ui.ctx(), Id::unique("ui-settings keys to record"), WIDTH, |ui| {
        dialog::title(ui, TITLE);
        dialog::text(ui, SAYS);
        dialog::gap(ui);
        let mut set = before;
        let layout = page.view.input_keys.drawing.get_or_insert_with(drawing);
        let board: Vec<BoardKey<'_>> = layout
            .caps
            .iter()
            .map(|cap| BoardKey {
                cell: [cap.cell.x, cap.cell.y, u16::from(cap.cell.w), u16::from(cap.cell.h)],
                label: &cap.label,
                // Space is a bar without a word.
                name: if cap.label.is_empty() { "Space" } else { &cap.label },
                is_on: matches!(cap.key, CapKey::Key(key) if set.contains(key)),
                is_marked: false,
            })
            .collect();
        let grid = (layout.width, layout.height);
        let switched = keyboard::board(ui, &board, grid, "keys to record")
            .and_then(|index| layout.caps.get(index))
            .map(|cap| cap.key);
        if let Some(CapKey::Key(key)) = switched {
            if set.contains(key) {
                set.remove(key);
            } else {
                set.insert(key);
            }
        }
        dialog::text(ui, &summary(set));
        let close = foot(ui, &mut set, is_new);
        (set, close)
    });
    let is_closed = modal.should_close();
    let (set, close) = modal.inner;
    if set != before {
        page.recording_mut().input_keys = set;
        page.commit(Field::InputKeys, When::Now, now);
    }
    close || is_closed
}

/// "Left hand", "None" and Done in the dialog's foot; whether Done was pressed.
fn foot(ui: &mut Ui, set: &mut KeySet, is_new: bool) -> bool {
    dialog::foot(ui, |ui| {
        let done = Button::primary("Done").named(DONE).show(ui);
        if is_new {
            done.request_focus();
        }
        if Button::secondary("None").named(NONE).show(ui).clicked() {
            *set = KeySet::EMPTY;
        }
        if Button::secondary("Left hand").named(LEFT_HAND).show(ui).clicked() {
            *set = KeySet::LEFT_HAND;
        }
        done.clicked()
    })
}
