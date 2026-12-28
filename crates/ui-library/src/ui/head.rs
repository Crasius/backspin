//! The library's controls in the app's head: the search "Search clips or tags" and, 10 after it,
//! the filter button (`super::filters`) and the View button ([`look`]). The app draws its name before them and the recorder's
//! state and the gear after them. While any clip is selected the selection bar stands in their
//! place.
//!
//! The head is the window's caption: what the controls leave of the row drags the window. The
//! search is 324 px wide where the row has the room; in a narrower window it gives way, down to
//! [`SEARCH_MIN`], so that [`HEAD_DRAG_ROOM`] of the row stays free.
//!
//! Ctrl+F goes to the search; Escape in it clears it. The search and the filter narrow the wall
//! (`crate::logic::filter`); with no clip at all they rest disabled.
//!
//! While the collections rail is closed, or the window leaves it no room, a button after the filter
//! opens it (`super::collections`); with no room it closes the details panel for the rail. The
//! filter and this button are the head's square buttons, as the gear is
//! (`ui_widgets::controls::dropdown::HeadButton`).

mod look;

use bsp_i18n::t;
use egui::{Key, Modifiers, Rect, Ui, pos2, vec2};
use ui_theme::theme::{icons, tokens};
use ui_widgets::controls::dropdown::HeadButton;
use ui_widgets::controls::field::{self, SearchLook};

use super::collections::history;
use super::{Page, filters};

/// The search's outer width: 300 and 12 of padding at either side, 324 across.
const SEARCH_WIDTH: f32 = tokens::SEARCH_WIDTH + 2.0 * SEARCH_PAD;
const SEARCH_PAD: f32 = 12.0;
/// The narrowest search: its hint still reads in full (our own number).
const SEARCH_MIN: f32 = 174.0;
/// Between the search and the buttons (`gap: 10px`), and between the buttons, which are one group.
const GAP: f32 = tokens::GAP_10;
const BUTTONS_GAP: f32 = tokens::SPACE_XS;
/// The stretch of the head's row that stays free to drag the window by, between the library's
/// controls and what the app draws at the row's end (our own number). The search gives way for it,
/// and the app cuts the recorder's state for it. It was 160 while the head began with the wordmark;
/// the 60 px the app's mark won there went here and not to the search.
pub const HEAD_DRAG_ROOM: f32 = 220.0;

/// Draws the controls into `ui` from its cursor, on its height's centre line, and moves the
/// cursor past them: the app's head gives the rest of the row to the recorder's state. The
/// selection bar takes the whole row.
pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>) {
    let room = ui.available_rect_before_wrap();
    let height = tokens::HEAD_CONTROL;
    let row = Rect::from_min_size(
        pos2(room.left(), room.center().y - height / 2.0),
        vec2(room.width(), height),
    );
    if !page.state.selection.is_empty() {
        page.state.filters.close();
        super::select::bar(ui, row, page);
        ui.advance_cursor_after_rect(row);
        return;
    }
    let has_clips = !page.model.shown().is_empty();
    let has_rail_button = super::rail_is_hidden(ui, page.state);
    let used = ui_widgets::within(ui, row, |ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        ui.horizontal_centered(|ui| {
            if !has_clips {
                ui.disable();
            }
            let buttons = if has_rail_button { 3.0 } else { 2.0 };
            let is_history = history::is_open(page);
            let hint = if is_history { t!("history.search") } else { t!("head.search") };
            search(ui, &mut page.filter.search, (hint, buttons));
            ui.spacing_mut().item_spacing.x = BUTTONS_GAP;
            // The history narrows by its own bar.
            ui.add_enabled_ui(!is_history, |ui| filters::button(ui, page));
            look::button(ui, page);
            if has_rail_button {
                rail_button(ui, page);
            }
        })
        .response
        .rect
    });
    ui.advance_cursor_after_rect(used);
}

/// Opens the collections rail; without room for it beside the details panel, that closes.
fn rail_button(ui: &mut Ui, page: &mut Page<'_>) {
    let tip = t!("head.show_rail");
    if HeadButton::new(icons::SIDEBAR_SIMPLE, (tip, tip)).show(ui).clicked() {
        page.state.collections.is_closed = false;
        if super::rail_is_hidden(ui, page.state) {
            super::set_details(page.state, false);
        }
    }
}

/// The search field; Ctrl+F focuses it, Escape in it clears it. `buttons` stand after it.
fn search(ui: &mut Ui, query: &mut String, (hint, buttons): (&str, f32)) {
    let buttons = buttons * (tokens::HEAD_CONTROL + BUTTONS_GAP) - BUTTONS_GAP;
    let beside = GAP + buttons + HEAD_DRAG_ROOM;
    let width = (ui.available_width() - beside).clamp(SEARCH_MIN, SEARCH_WIDTH);
    let response = field::search_field(ui, query, (hint, SearchLook::Header), width);
    if ui.is_enabled() && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::F)) {
        response.request_focus();
    }
    if response.lost_focus() && ui.input(|input| input.key_pressed(Key::Escape)) {
        query.clear();
    }
    response.on_hover_text(t!("head.search_tip"));
}
