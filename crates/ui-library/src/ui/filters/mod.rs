//! The wall's filter (the game and tag lists in one place): the head's square button after the
//! search (`ui_widgets::controls::dropdown::HeadButton`), its popover, and a chip per active filter
//! in a slim row over the wall.
//!
//! - **The head keeps its room.** The head is the window's caption, so its free part drags the
//!   window. The filter takes one square there, whatever it filters by, and the search gives way
//!   before the head's free part falls under [`crate::HEAD_DRAG_ROOM`] (`super::head`).
//! - **The button** ([`button`]) opens the popover and says how many filters are on: a small
//!   count inside its corner, and "2 active" as its value for screen readers. A second click,
//!   Escape, a press outside and the window losing the focus close the popover (`popover`,
//!   Closing from outside); Escape gives the focus back to the button.
//! - **The popover** ([`popover`]) holds every filter: at the left the fields (Game, the chosen
//!   game's sub-filters, Tag), each with its value, then Favourites and Clear all; at the right the
//!   values of the open field with their clip counts, the most used first, and a search over a long
//!   list. A pick stays in the popover, so the user combines filters in one visit while the wall
//!   follows behind it.
//! - **The chips** ([`mod@chips`]) show every active filter over the wall without opening anything;
//!   each removes itself, and Clear all removes them together. The row exists only while a
//!   filter is on, and a filter change starts the wall at its top, so no tile jumps under it.
//!
//! The lists and the chips' words come from `crate::logic::derived`, counted once per library
//! or filter change; this module only draws them.

mod chips;
mod popover;

use bsp_i18n::t;
use egui::{PointerButton, Ui};
use ui_theme::theme::icons;
use ui_widgets::controls::dropdown::HeadButton;

pub(super) use self::chips::{high, row, show as chips};
use self::popover::Open;
use super::Page;

/// What the filter keeps between frames: the open popover.
#[derive(Default)]
pub(crate) struct State {
    open: Option<Open>,
}

impl State {
    /// Closes the popover: the head shows something else in the button's place.
    pub(super) fn close(&mut self) {
        self.open = None;
    }
}

/// The filter button, and its popover while open.
pub(super) fn button(ui: &mut Ui, page: &mut Page<'_>) {
    let pass = ui.ctx().cumulative_pass_nr();
    // A popover the head stopped drawing (another page stood in front) is closed.
    if page.state.filters.open.as_ref().is_some_and(|open| !open.was_drawn_before(pass)) {
        page.state.filters.close();
    }
    let active = page.filter.narrowings().count();
    let is_open = page.state.filters.open.is_some();
    // Under an open popover the tooltip would cover its first row: the lit button shows none.
    let words = (t!("filters.button"), t!("filters.button_name"));
    let response = HeadButton::new(icons::FUNNEL_SIMPLE, words)
        .lit(is_open)
        .count((active > 0).then(|| count_text(active)))
        .value(t!("filters.active", count = active))
        .show(ui);
    if response.clicked() {
        page.state.filters.open = if is_open {
            popover::hide(ui.ctx());
            None
        } else {
            // Enter, Space or a screen reader opened it: the keyboard goes on inside it.
            let by_keyboard = !response.clicked_by(PointerButton::Primary);
            if by_keyboard {
                ui_widgets::focus::use_keyboard(ui.ctx());
            }
            Some(Open::new(pass, by_keyboard))
        };
    }
    popover::show(ui, page, &response);
}

/// The count of active filters as words; there are never more than the fields.
fn count_text(active: usize) -> &'static str {
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    DIGITS.get(active).copied().unwrap_or("9")
}
