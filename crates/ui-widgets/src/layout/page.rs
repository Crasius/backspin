//! A settings page's frame, one for the app's own settings pages and for every add-on page, so the
//! two look as one:
//!
//! - [`area`]: the page's vertical scroll area under its head (`super::panel::page_head_in`, with
//!   the page's title, `super::panel::head_title`), 24 above and 20 beside: the head's side
//!   padding, so the title and the cards start on one edge. The content fills the area's whole
//!   width: no page has a fixed column that leaves an empty band beside it (a fixed column such as
//!   the Cloud storage page's former 640 px column left half of a 1920 px window empty).
//! - [`columns`]: a line of two equal columns [`COLUMN_GAP`] apart (`grid-template-columns: 1fr
//!   1fr`) once each column gets at least the line's minimum; under that the right one stacks
//!   under the left in one step (UL-12). The minimum is the page's own: [`CARD_MIN`] for cards of
//!   switches and dropdowns, wider for cards whose rows hold text fields.
//! - [`split`]: columns at other shares (a game page's `2fr 1fr`).
//!
//! Why columns and no readable maximum on the page: a settings row reads label left, control
//! right, and its eye path grows with the card. Two columns keep each card near half the
//! window, so the row stays readable at 1920 px without leaving the window's right half empty;
//! the controls themselves take the room their text needs (`controls::field`,
//! `controls::stepper`).

use egui::{Margin, Rect, ScrollArea, Ui, UiBuilder, pos2, vec2};
use ui_theme::theme::tokens;

/// The page's padding above and below (`padding-top: 24px`), and beside: the head's
/// (`tokens::HEAD_PAD`).
pub const PAD_TOP: i8 = 24;
pub const PAD_SIDE: i8 = 20;
/// Between lines or groups (`gap: 20px`).
pub const LINE_GAP: f32 = 20.0;
/// Between the two columns of a line (`gap: 24px`).
pub const COLUMN_GAP: f32 = tokens::SPACE_XL;
/// The narrowest column of a line of cards whose rows hold switches, dropdowns and steppers
/// (our own number: room for a label beside a 170 px dropdown).
pub const CARD_MIN: f32 = 420.0;

/// The page's scroll area (module doc), salted with `salt`.
pub fn area(salt: &str) -> ScrollArea {
    let margin = Margin { left: PAD_SIDE, right: PAD_SIDE, top: PAD_TOP, bottom: PAD_TOP };
    ScrollArea::vertical().id_salt(salt).auto_shrink(false).content_margin(margin)
}

/// The narrowest width that keeps two columns of at least `min` each.
pub fn two_columns(min: f32) -> f32 {
    2.0 * min + COLUMN_GAP
}

/// One line of two equal columns of at least `min` each (module doc), `right` under `left`
/// below [`two_columns`]; both closures get `state`.
pub fn columns<S, L, R>(ui: &mut Ui, state: &mut S, min: f32, left: L, right: Option<R>)
where
    L: FnOnce(&mut Ui, &mut S),
    R: FnOnce(&mut Ui, &mut S),
{
    if ui.available_width() < two_columns(min) {
        left(ui, state);
        if let Some(right) = right {
            ui.add_space(LINE_GAP);
            right(ui, state);
        }
        return;
    }
    split(ui, state, (1.0, 1.0), left, right);
}

/// Columns at `shares` of the width, [`COLUMN_GAP`] apart, each drawn by its closure; the
/// cursor moves below the taller one.
pub fn split<S, L, R>(ui: &mut Ui, state: &mut S, shares: (f32, f32), left: L, right: Option<R>)
where
    L: FnOnce(&mut Ui, &mut S),
    R: FnOnce(&mut Ui, &mut S),
{
    let top = ui.cursor().min;
    let room = ui.available_width() - COLUMN_GAP;
    let first = room * shares.0 / (shares.0 + shares.1);
    let column =
        |x: f32, width: f32| Rect::from_min_size(pos2(x, top.y), vec2(width, f32::INFINITY));
    let mut used = Rect::from_min_size(top, vec2(ui.available_width(), 0.0));
    let mut child = ui.new_child(UiBuilder::new().id_salt("left").max_rect(column(top.x, first)));
    child.spacing_mut().item_spacing = vec2(0.0, 0.0);
    left(&mut child, state);
    used = used.union(child.min_rect());
    if let Some(right) = right {
        let x = top.x + first + COLUMN_GAP;
        let mut child =
            ui.new_child(UiBuilder::new().id_salt("right").max_rect(column(x, room - first)));
        child.spacing_mut().item_spacing = vec2(0.0, 0.0);
        right(&mut child, state);
        used = used.union(child.min_rect());
    }
    ui.advance_cursor_after_rect(used);
}

#[cfg(test)]
mod tests {
    use egui::vec2;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::{CARD_MIN, area, columns, two_columns};
    use crate::layout::panel::{card, group_title};

    /// The rects of the groups "Left" and "Right" on a page `width` wide.
    fn groups_at(width: f32) -> (egui::Rect, egui::Rect) {
        let mut harness = Harness::builder()
            .with_size(vec2(width, 600.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(|ui| {
                area("test page").show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    columns(ui, &mut (), CARD_MIN, group("Left"), Some(group("Right")));
                });
            });
        harness.run();
        (harness.get_by_label("Left").rect(), harness.get_by_label("Right").rect())
    }

    /// A group named `name` over a card of one row.
    fn group(name: &'static str) -> impl FnOnce(&mut egui::Ui, &mut ()) {
        move |ui, ()| {
            group_title(ui, name);
            card(ui, None, |ui, rows| rows.setting(ui, ("A row", None), |_| {}));
        }
    }

    fn level(a: egui::Rect, b: egui::Rect) -> bool {
        (a.top() - b.top()).abs() < 0.5
    }

    #[test]
    fn a_line_fills_the_page_in_two_columns_and_stacks_in_one_step_below_their_minimum() {
        // kittest's 8 px panel margin at each side, then the page's padding.
        let side = 8.0 + f32::from(super::PAD_SIDE);
        let pad = 2.0 * side;
        let (left, right) = groups_at(1920.0);
        assert!((right.right() - (1920.0 - side)).abs() < 1.0, "{right:?}");
        assert!((left.width() - right.width()).abs() < 1.0, "equal columns");
        assert!(level(left, right), "side by side");
        let wide_enough = two_columns(CARD_MIN) + pad;
        let (left, right) = groups_at(wide_enough);
        assert!(level(left, right) && left.width() >= CARD_MIN - 0.5, "{left:?}");
        let (left, right) = groups_at(wide_enough - 10.0);
        assert!(right.top() > left.bottom(), "stacked: {left:?} {right:?}");
        assert!((left.width() - right.width()).abs() < 1.0, "both full width");
    }
}
