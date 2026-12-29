//! The input rows: what the recorder stores of the user's mouse and keys.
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
//! - On a game's page the three recording rows are the game's own rows like every other
//!   (`super`), and the board edits the game's keys.

use bsp_i18n::{Text, t, text};
use bsp_input::keys::{self, KeyNames, Layout};
use bsp_model::clip::overlay::{Cap, CapKey, KeySet};
use bsp_model::game::GameId;
use egui::{Id, Ui};
use ui_theme::theme;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::keyboard::{self, BoardKey};
use ui_widgets::controls::toggles;
use ui_widgets::layout::dialog;

use super::switch;
use crate::logic::fields::Field;
use crate::page::{Page, SettingsPage};
use crate::save::When;
use crate::ui::about::activity::Dialog;
use crate::ui::controls;
use crate::ui::table::RowId;

/// The dialog's width, which is the drawing's (as the Sharper regions board's).
const WIDTH: f32 = 720.0;
pub(crate) const TITLE: Text = text!("row.input_keys");
const SAYS: Text = text!("input.says");
/// The row's button and the dialog's buttons, as screen readers name them.
pub(crate) const EDIT: Text = text!("input.edit");
pub(crate) const DONE: Text = text!("input.done");
pub(crate) const LEFT_HAND: Text = text!("input.left_hand_name");
pub(crate) const NONE: Text = text!("input.none_name");
/// Why "Record press depth" is off while input is not recorded.
pub(crate) const DEPTH_OFF: Text = text!("input.depth_off");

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
    t!("input.count", count)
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
            if controls::button(ui, t!("button.edit"), EDIT.get()) {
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
    t!("input.summary", count = set.len())
}

/// The dialog; true when the user closed it.
fn draw(ui: &Ui, page: &mut SettingsPage, now: f64) -> bool {
    let is_new = page.view.input_keys.dialog == Dialog::Opening;
    let before = page.recording().input_keys;
    let modal = dialog::show(ui.ctx(), Id::unique("ui-settings keys to record"), WIDTH, |ui| {
        dialog::title(ui, TITLE.get());
        dialog::text(ui, SAYS.get());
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
                name: if cap.label.is_empty() { t!("key.play_cap") } else { &cap.label },
                is_on: matches!(cap.key, CapKey::Key(key) if set.contains(key)),
            })
            .collect();
        let grid = (layout.width, layout.height);
        let switched = keyboard::board(ui, &board, grid, t!("input.board"))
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
        let done = Button::primary(t!("button.done")).named(DONE.get()).show(ui);
        if is_new {
            done.request_focus();
        }
        if Button::secondary(t!("input.none")).named(NONE.get()).show(ui).clicked() {
            *set = KeySet::EMPTY;
        }
        if Button::secondary(t!("input.left_hand")).named(LEFT_HAND.get()).show(ui).clicked() {
            *set = KeySet::LEFT_HAND;
        }
        done.clicked()
    })
}
