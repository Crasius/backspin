//! The library's controls in the app's head: the search "Search clips or tags" and, 10 after it,
//! the filter button (`super::filters`). The app draws its name before them and the recorder's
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
//! While the add-ons' rail is closed, or the window leaves it no room, a button after the filter
//! opens it (`super::added::rail`); with no room it closes the details panel for the rail. The
//! filter and this button are the head's square buttons, as the gear is
//! (`ui_widgets::controls::dropdown::HeadButton`).

use bsp_i18n::t;
use egui::{Key, Modifiers, Rect, Ui, pos2, vec2};
use ui_theme::theme::{icons, tokens};
use ui_view::Painter;
use ui_widgets::controls::dropdown::HeadButton;
use ui_widgets::controls::field::{self, SearchLook};

use super::{Page, areas, filters};

/// The search's outer width: 300 and 12 of padding at either side, 324 across.
const SEARCH_WIDTH: f32 = tokens::SEARCH_WIDTH + 2.0 * SEARCH_PAD;
const SEARCH_PAD: f32 = 12.0;
/// The narrowest search: its hint still reads in full (our own number).
const SEARCH_MIN: f32 = 190.0;
/// Between the head's controls (`gap: 10px`).
const GAP: f32 = tokens::GAP_10;
/// The stretch of the head's row that stays free to drag the window by, between the library's
/// controls and what the app draws at the row's end (our own number). The search gives way for it,
/// and the app cuts the recorder's state for it. It was 160 while the head began with the wordmark;
/// the 60 px the app's mark won there went here and not to the search.
pub const HEAD_DRAG_ROOM: f32 = 220.0;

/// Draws the controls into `ui` from its cursor, on its height's centre line, and moves the
/// cursor past them: the app's head gives the rest of the row to the recorder's state. The
/// selection bar takes the whole row.
pub(super) fn show(ui: &mut Ui, page: &mut Page<'_>, painter: Option<Painter<'_>>) {
    let room = ui.available_rect_before_wrap();
    let height = tokens::HEAD_CONTROL;
    let row = Rect::from_min_size(
        pos2(room.left(), room.center().y - height / 2.0),
        vec2(room.width(), height),
    );
    if !page.state.selection.is_empty() {
        page.state.filters.close();
        areas::bar(ui, row, page, painter);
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
            let buttons = if has_rail_button { 2.0 } else { 1.0 };
            search(ui, &mut page.filter.search, buttons);
            filters::button(ui, page);
            if has_rail_button {
                rail_button(ui, page);
            }
        })
        .response
        .rect
    });
    ui.advance_cursor_after_rect(used);
}

/// Opens the rail; without room for it beside the details panel, that closes.
fn rail_button(ui: &mut Ui, page: &mut Page<'_>) {
    let words = page.state.added.lists.words().map(|(show, _)| show.to_owned());
    let words = words.filter(|words| !words.is_empty());
    let tip = words.as_deref().unwrap_or_else(|| t!("head.show_rail"));
    if HeadButton::new(icons::SIDEBAR_SIMPLE, (tip, tip)).show(ui).clicked() {
        page.state.added.is_rail_closed = false;
        if super::rail_is_hidden(ui, page.state) {
            super::set_details(page.state, false);
        }
    }
}

/// The search field; Ctrl+F focuses it, Escape in it clears it. `buttons` stand after it.
fn search(ui: &mut Ui, query: &mut String, buttons: f32) {
    let beside = buttons * (GAP + tokens::HEAD_CONTROL) + HEAD_DRAG_ROOM;

    let width = (ui.available_width() - beside).clamp(SEARCH_MIN, SEARCH_WIDTH);
    let response = field::search_field(ui, query, (t!("head.search"), SearchLook::Header), width);
    if ui.is_enabled() && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::F)) {
        response.request_focus();
    }
    if response.lost_focus() && ui.input(|input| input.key_pressed(Key::Escape)) {
        query.clear();
    }
    response.on_hover_text(t!("head.search_tip"));
}
