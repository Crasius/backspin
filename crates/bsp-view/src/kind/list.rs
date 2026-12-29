//! Many rows, drawn as far as they are in view.
//!
//! The add-on makes a window of the rows ([`Kind::List`]'s `first` and its children); the app asks
//! for another one before the user scrolls out of it ([`wanted`]), and draws a quiet line for a row
//! that is not here yet. In a room lower than its rows a list scrolls in itself; on a page that
//! scrolls it is as high as all of them, and what is in view there decides.
//!
//! Rows are of one height, or of as many as the add-on names ([`Heights`]). A row that heads those
//! below it stays at the top while they pass, and the next head pushes it out.

use std::ops::Range;

use backspin_contract::view::{Kind, Look, Node, On, Scrolls, Space, Value};

use super::{Gives, Here, Nature, Widget};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look::{self, APP_PART, LEAST_BLOCK};
use crate::plain::Parts;
use crate::stage::{Color, Paint, Round, Scrolled, Stage};
use crate::view::{View, child_id};

/// Rows asked for beyond those in view, at least, at either side.
const AROUND: u32 = 20;

pub(crate) struct List<'a> {
    pub count: u32,
    pub row_height: f32,
    pub first: u32,
    pub heights: &'a [(u32, f32)],
    pub heads: &'a [u32],
    pub has_head: bool,
}

/// Where the rows begin, found without going through all of them.
struct Heights {
    count: u32,
    /// The runs of rows of one height: the first one, where it begins, and the height.
    runs: Vec<(u32, f32, f32)>,
    /// How high all of them are.
    all: f32,
}

#[expect(clippy::cast_precision_loss, reason = "a list's height in points")]
fn high(count: u32, row: f32) -> f32 {
    count as f32 * row
}

impl Heights {
    fn of(list: &List<'_>) -> Self {
        let mut runs = Vec::with_capacity(list.heights.len() + 1);
        let (mut at, mut top) = (0_u32, 0.0);
        // What the runs leave out is as high as the rows of a list without them.
        for (count, row) in list.heights.iter().copied().chain([(u32::MAX, list.row_height)]) {
            let count = count.min(list.count - at);
            if count > 0 {
                runs.push((at, top, row.max(1.0)));
                (at, top) = (at + count, top + high(count, row.max(1.0)));
            }
        }
        Self { count: list.count, runs, all: top }
    }

    /// Where a row begins, and how high it is.
    fn place(&self, row: u32) -> (f32, f32) {
        let run = self.runs.partition_point(|(first, ..)| *first <= row).checked_sub(1);
        let run = run.and_then(|at| self.runs.get(at));
        run.map_or((0.0, 0.0), |(first, top, own)| (top + high(row - first, *own), *own))
    }

    /// The row that is so far down.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a row's place, not below zero, and a list has fewer than u32 can count"
    )]
    fn row_at(&self, down: f32) -> u32 {
        let run = self.runs.partition_point(|(_, top, _)| *top <= down).checked_sub(1);
        let Some((first, top, own)) = run.and_then(|at| self.runs.get(at)) else { return 0 };
        (first + ((down - top) / own).max(0.0) as u32).min(self.count)
    }

    /// The rows a window from `top` to `bottom` shows, and one more.
    fn in_view(&self, top: f32, bottom: f32) -> Range<u32> {
        let first = self.row_at(top);
        first..self.row_at(bottom).saturating_add(1).clamp(first, self.count)
    }
}

/// What tells the child at `index` of `node` apart from the others: the number of the row in a long
/// list, whatever window of the rows is made, and its place in any other node.
pub(crate) fn number(node: &Node, index: usize) -> usize {
    let Kind::List { first, heads, has_head, .. } = &node.kind else { return index };
    match index.checked_sub(usize::from(*has_head)) {
        Some(at) => *first as usize + at,
        // The head of the rows that are made.
        None => {
            heads.iter().rev().find(|head| *head < first).map_or(usize::MAX, |own| *own as usize)
        }
    }
}

impl List<'_> {
    /// The node of a row, and its place among the children.
    fn row<'d>(&self, node: &'d Node, row: u32) -> Option<(&'d Node, usize)> {
        let at = match row.checked_sub(self.first) {
            Some(at) => at as usize + usize::from(self.has_head),
            None if self.has_head && self.head_before(self.first) == Some(row) => 0,
            None => return None,
        };
        node.children.get(at).map(|own| (own, at))
    }

    /// The head a row stands under, or that it is.
    fn head_before(&self, row: u32) -> Option<u32> {
        let next = self.heads.partition_point(|head| *head <= row);
        self.heads.get(next.checked_sub(1)?).copied()
    }

    /// The rows in `rect`, as far as they are on the screen.
    fn rows<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &mut S::Floor,
        here: Here<'d>,
        heights: &Heights,
    ) {
        let Here { node, id, rect, .. } = here;
        let screen = view.stage.seen(on).cut(rect);
        let (top, bottom) = (screen.min.y - rect.min.y, screen.max.y - rect.min.y);
        let seen = if top < bottom { heights.in_view(top, bottom) } else { 0..0 };
        let stands = |top: f32, height: f32| {
            let at = Pos::new(rect.min.x, rect.min.y + top);
            Rect::sized(at, Size::new(rect.width(), height))
        };
        // The row that is drawn at the top in place of where it stands.
        let head = self.held(heights, top).filter(|_| !seen.is_empty());
        for at in seen.clone().filter(|at| head.is_none_or(|(head, _)| head != *at)) {
            let (top, height) = heights.place(at);
            let rect = stands(top, height);
            if let Some((row, at)) = self.row(node, at) {
                let id = child_id((node, id), row, at);
                view.in_room(rect.width(), |view| view.draw(on, row, id, rect));
            } else {
                view.stage.paint(on, Paint::Skeleton { rect: quiet(rect), round: Round::Small });
            }
        }
        if let Some((head, top)) = head
            && let Some((row, at)) = self.row(node, head)
        {
            let rect = stands(top, heights.place(head).1);
            let (round, fill) = (Round::None, Color::Ground);
            S::cut(view, on, screen, |view, on| {
                view.stage.paint(on, Paint::Plate { rect, round, fill, of: None, edge: None });
                let id = child_id((node, id), row, at);
                view.in_room(rect.width(), |view| view.draw(on, row, id, rect));
            });
        }
        let made = node.children.len().saturating_sub(usize::from(self.has_head));
        let end = self.first.saturating_add(u32::try_from(made).unwrap_or(u32::MAX));
        // The head is here as well; where it stands right above, there is nothing to ask for.
        let above = self.first.checked_sub(1).filter(|_| self.has_head);
        let is_right_above = above.is_some() && self.head_before(self.first) == above;
        let have = self.first - u32::from(is_right_above)..end;
        ask(view, on, (node, id), wanted(&have, &seen, self.count));
    }

    /// The head of what stands at `top` and where it is held: at the top, or pushed out by the next.
    fn held(&self, heights: &Heights, top: f32) -> Option<(u32, f32)> {
        let head = self.head_before(heights.row_at(top))?;
        let height = heights.place(head).1;
        let next = self.heads.partition_point(|own| *own <= head);
        let pushed = self.heads.get(next).map_or(top, |own| heights.place(*own).0 - height);
        Some((head, top.min(pushed)))
    }
}

impl Widget for List<'_> {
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
        Heights::of(self).all
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let heights = Heights::of(self);
        let all = heights.all;
        if all <= here.rect.height() + 0.5 {
            return self.rows(view, on, here, &heights);
        }
        S::scroll(
            view,
            on,
            Scrolled { id: here.id, rect: here.rect, how: Scrolls::default(), stops: &[] },
            |_, _, _| all,
            |view, on, rect| {
                self.rows(view, on, Here { rect, ..here }, &heights);
            },
        );
    }

    fn plain(&self, look: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        let (heights, mut rows) = (Heights::of(self), parts.read());
        let first = self.first.saturating_sub(u32::from(self.has_head));
        for (row, at) in rows.iter_mut().zip(first..) {
            row.look.height = Some(heights.place(at).1);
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
    use backspin_contract::view::{Kind, Node};

    use super::{Heights, List, number, wanted};

    const EVEN: List<'_> =
        List { count: 100, row_height: 24.0, first: 0, heights: &[], heads: &[], has_head: false };

    #[test]
    fn a_row_is_the_same_one_whatever_window_of_the_rows_is_made() {
        let list = |first, has_head| -> Node {
            let (heights, heads) = (Vec::new(), vec![0, 50]);
            Kind::List { count: 100, row_height: 24.0, first, heights, heads, has_head }.into()
        };
        assert_eq!([0, 7].map(|at| number(&list(10, false), at)), [10, 17]);
        assert_eq!([0, 1, 5].map(|at| number(&list(13, true), at)), [0, 13, 17]);
        assert_eq!(number(&list(60, true), 0), 50);
        assert_eq!(number(&Kind::Row.into(), 7), 7);
    }

    #[test]
    fn rows_in_view_are_those_the_window_cuts_or_holds() {
        let rows = |count, row_height| Heights::of(&List { count, row_height, ..EVEN });
        assert_eq!(rows(1_000, 50.0).in_view(100.0, 400.0), 2..9);
        assert_eq!(rows(3, 50.0).in_view(0.0, 300.0), 0..3, "no more than there are");
        assert_eq!(rows(0, 50.0).in_view(0.0, 300.0), 0..0, "an empty list");
    }

    #[test]
    fn rows_of_several_heights_are_found_and_a_head_is_held_until_the_next_pushes_it() {
        let heights = [(1, 40.0), (5, 20.0), (1, 40.0)];
        let list = List { count: 12, row_height: 20.0, heights: &heights, heads: &[0, 6], ..EVEN };
        let rows = Heights::of(&list);
        assert!((rows.all - (40.0 + 100.0 + 40.0 + 100.0)).abs() < 0.01);
        assert_eq!([0, 1, 6, 7, 11].map(|row| rows.place(row).0), [0.0, 40.0, 140.0, 180.0, 260.0]);
        assert_eq!([0.0, 39.0, 41.0, 139.0, 141.0].map(|at| rows.row_at(at)), [0, 0, 1, 5, 6]);
        let cases = [(0.0, (0, 0.0)), (60.0, (0, 60.0)), (120.0, (0, 100.0)), (150.0, (6, 150.0))];
        for (top, expected) in cases {
            assert_eq!(list.held(&rows, top), Some(expected), "{top}");
        }
        assert_eq!(EVEN.held(&Heights::of(&EVEN), 60.0), None);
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
