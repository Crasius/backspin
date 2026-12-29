//! Many rows of one height, drawn as far as they are in view.
//!
//! The add-on makes a window of the rows ([`Kind::List`]'s `first` and its children); the app asks
//! for another one before the user scrolls out of it ([`wanted`]), and draws a quiet line for a row
//! that is not here yet. In a room lower than its rows a list scrolls in itself; on a page that
//! scrolls it is as high as all of them, and what is in view there decides.

use std::ops::Range;

use backspin_contract::view::{Kind, Node, On, Value};
use egui::{Id, Rect, ScrollArea, Ui, vec2};
use ui_theme::theme::tokens;
use ui_widgets::feedback::skeleton::{self, Loading};

use crate::layout;
use crate::painter::Drawer;

/// Rows asked for beyond those in view, at least, at either side.
const AROUND: u32 = 20;

#[expect(clippy::cast_precision_loss, reason = "a list's height in points")]
pub(crate) fn height(count: u32, row: f32) -> f32 {
    count as f32 * row
}

/// The rows of `count`, each `row` high, that `view` shows of a list that starts at `top`.
fn in_view(view: egui::Rangef, top: f32, (count, row): (u32, f32)) -> Range<u32> {
    let row = row.max(1.0);
    let at = |y: f32| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a row's place, not below zero, and a list has fewer than u32 can count"
        )]
        let at = ((y - top) / row).max(0.0) as u32;
        at.min(count)
    };
    at(view.min)..at(view.max + row).max(at(view.min))
}

/// The rows to ask for while the add-on has made `have` and the user sees `seen`: nothing while a
/// quarter of a window is left at each side.
fn wanted(have: &Range<u32>, seen: &Range<u32>, count: u32) -> Option<(u32, u32)> {
    if seen.is_empty() {
        return None;
    }
    let around = AROUND.max(seen.end - seen.start);
    let near = around / 4;
    let is_covered =
        have.start <= seen.start.saturating_sub(near) && have.end >= (seen.end + near).min(count);
    if is_covered {
        return None;
    }
    let first = seen.start.saturating_sub(around);
    Some((first, (seen.end + around).min(count) - first))
}

pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    let Kind::List { count, row_height, .. } = node.kind else { return };
    let total = height(count, row_height);
    if total <= rect.height() + 0.5 {
        let view = ui.clip_rect().intersect(rect);
        rows(d, ui, node, id, (rect, view));
        return;
    }
    ScrollArea::vertical().id_salt("rows").auto_shrink(false).show_viewport(ui, |ui, _| {
        let width = ui.available_width() - tokens::SCROLL_GUTTER;
        let (own, _) = ui.allocate_exact_size(vec2(width, total), egui::Sense::hover());
        rows(d, ui, node, id, (own, ui.clip_rect()));
    });
}

/// The rows of the list `own` that `view` shows.
fn rows<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &mut Ui,
    node: &'d Node,
    id: Id,
    (own, view): (Rect, Rect),
) {
    let Kind::List { count, row_height, first } = node.kind else { return };
    let seen = in_view(view.y_range(), own.top(), (count, row_height));
    let made = u32::try_from(node.children.len()).unwrap_or(u32::MAX);
    let have = first..first.saturating_add(made);
    for at in seen.clone() {
        let top = own.top() + height(at, row_height);
        let rect = Rect::from_min_size(egui::pos2(own.left(), top), vec2(own.width(), row_height));
        let row = at.checked_sub(first).and_then(|at| node.children.get(at as usize));
        match row {
            Some(row) => {
                let id = layout::child_id(row, id, at as usize);
                layout::draw(d, ui, row, id, rect);
            }
            None => {
                let line = rect.shrink2(vec2(tokens::SPACE_S, rect.height() / 3.0));
                let line = line.with_max_x(line.left() + line.width() * 0.4);
                let loading = Loading { id: d.id, generation: 0 };
                skeleton::paint(ui, line, tokens::RADIUS_SMALL.into(), loading);
            }
        }
    }
    ask(d, ui, node, id, wanted(&have, &seen, count));
}

/// Asks for rows, once until the add-on has answered.
fn ask(d: &Drawer<'_, '_>, ui: &Ui, node: &Node, id: Id, wanted: Option<(u32, u32)>) {
    let asked_id = id.with("asked");
    let Some((first, count)) = wanted else {
        ui.data_mut(|data| data.remove::<(u32, u64)>(asked_id));
        return;
    };
    let now = (first, d.answers);
    if ui.data(|data| data.get_temp::<(u32, u64)>(asked_id)) != Some(now) {
        ui.data_mut(|data| data.insert_temp(asked_id, now));
        d.act(node, On::Change, Value::Range(first, count));
    }
}

#[cfg(test)]
mod tests {
    use egui::Rangef;

    use super::{in_view, wanted};

    #[test]
    fn rows_in_view_are_those_the_window_cuts_or_holds() {
        let view = Rangef::new(100.0, 400.0);
        assert_eq!(in_view(view, 0.0, (1_000, 50.0)), 2..9);
        assert_eq!(in_view(view, 100.0, (3, 50.0)), 0..3, "no more than there are");
        assert_eq!(in_view(view, 900.0, (10, 50.0)), 0..0, "below the window");
        assert!(in_view(view, -5_000.0, (10, 50.0)).is_empty(), "above it");
    }

    #[test]
    fn other_rows_are_asked_for_before_the_user_reaches_the_end() {
        assert_eq!(wanted(&(0..40), &(0..10), 1_000), None, "the first window is enough");
        assert_eq!(wanted(&(0..40), &(30..40), 1_000), Some((10, 50)), "close to the end");
        assert_eq!(wanted(&(0..40), &(500..510), 1_000), Some((480, 50)), "a jump");
        assert_eq!(wanted(&(960..1_000), &(990..1_000), 1_000), None, "there is no more");
        assert_eq!(wanted(&(0..0), &(0..0), 0), None, "an empty list");
    }
}
