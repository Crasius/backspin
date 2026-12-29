//! Many rows of one height, drawn as far as they are in view.
//!
//! The add-on makes a window of the rows ([`Kind::List`]'s `first` and its children); the app asks
//! for another one before the user scrolls out of it ([`wanted`]), and draws a quiet line for a row
//! that is not here yet. In a room lower than its rows a list scrolls in itself; on a page that
//! scrolls it is as high as all of them, and what is in view there decides.

use std::ops::Range;

use backspin_contract::view::{Kind, Look, Node, On, Space, Value};

use super::{Gives, Here, Nature, Widget};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look::{self, APP_PART, LEAST_BLOCK};
use crate::plain::Parts;
use crate::stage::{Paint, Round, Stage};
use crate::view::{View, child_id};

/// Rows asked for beyond those in view, at least, at either side.
const AROUND: u32 = 20;

pub(crate) struct List {
    pub count: u32,
    pub row_height: f32,
    pub first: u32,
}

impl List {
    #[expect(clippy::cast_precision_loss, reason = "a list's height in points")]
    fn height(&self, count: u32) -> f32 {
        count as f32 * self.row_height
    }

    /// The rows in `rect`, as far as they are on the screen.
    fn rows<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let Here { node, id, rect, .. } = here;
        let screen = view.stage.seen(on).cut(rect);
        let seen = in_view((screen.min.y, screen.max.y), rect.min.y, (self.count, self.row_height));
        let made = u32::try_from(node.children.len()).unwrap_or(u32::MAX);
        let have = self.first..self.first.saturating_add(made);
        for at in seen.clone() {
            let place = Pos::new(rect.min.x, rect.min.y + self.height(at));
            let rect = Rect::sized(place, Size::new(rect.width(), self.row_height));
            let row = at.checked_sub(self.first).and_then(|at| node.children.get(at as usize));
            if let Some(row) = row {
                view.draw(on, row, child_id(row, id, at as usize), rect);
            } else {
                view.stage.paint(on, Paint::Skeleton { rect: quiet(rect), round: Round::Small });
            }
        }
        ask(view, on, (node, id), wanted(&have, &seen, self.count));
    }
}

impl Widget for List {
    fn nature(&self, _: &Node) -> Nature {
        Nature { gives: Gives::Way, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        _: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        APP_PART
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id).min(LEAST_BLOCK)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        _: (&'d Node, Id),
        _: f32,
    ) -> f32 {
        self.height(self.count)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let total = self.height(self.count);
        if total <= here.rect.height() + 0.5 {
            return self.rows(view, on, here);
        }
        S::scroll(
            view,
            on,
            here.id,
            here.rect,
            |_, _, _| total,
            |view, on, rect| {
                self.rows(view, on, Here { rect, ..here });
            },
        );
    }

    fn plain(&self, look: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        let mut rows = parts.read();
        for row in &mut rows {
            row.look.height = Some(self.row_height);
        }
        look.gap = look.gap.or(Some(Space::None));
        Some((Kind::Column, rows))
    }
}

/// The line in the place of a row that is not here yet.
fn quiet(row: Rect) -> Rect {
    let line = row.shrink(0.0);
    let (left, high) = (line.min.x + look::SMALL, line.height() / 3.0);
    let width = (line.width() - 2.0 * look::SMALL) * 0.4;
    Rect::new(Pos::new(left, line.min.y + high), Pos::new(left + width, line.max.y - high))
}

/// The rows of `count`, each `row` high, that a window from `top` to `bottom` shows of a list that
/// starts at `start`.
fn in_view((top, bottom): (f32, f32), start: f32, (count, row): (u32, f32)) -> Range<u32> {
    let row = row.max(1.0);
    let at = |y: f32| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a row's place, not below zero, and a list has fewer than u32 can count"
        )]
        let at = ((y - start) / row).max(0.0) as u32;
        at.min(count)
    };
    at(top)..at(bottom + row).max(at(top))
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

/// Asks for rows, once until the add-on has answered.
fn ask<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&Node, Id),
    wanted: Option<(u32, u32)>,
) {
    let asked_id = id.with("asked");
    let asked = view.stage.recall::<(u32, u64)>(on, asked_id);
    let now = wanted.map(|(first, _)| (first, view.answers));
    if asked == now {
        return;
    }
    view.stage.keep(on, asked_id, now);
    if let Some((first, count)) = wanted {
        view.act(node, On::Change, Value::Range { first, count });
    }
}

#[cfg(test)]
mod tests {
    use super::{in_view, wanted};

    #[test]
    fn rows_in_view_are_those_the_window_cuts_or_holds() {
        let window = (100.0, 400.0);
        assert_eq!(in_view(window, 0.0, (1_000, 50.0)), 2..9);
        assert_eq!(in_view(window, 100.0, (3, 50.0)), 0..3, "no more than there are");
        assert_eq!(in_view(window, 900.0, (10, 50.0)), 0..0, "below the window");
        assert!(in_view(window, -5_000.0, (10, 50.0)).is_empty(), "above it");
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
