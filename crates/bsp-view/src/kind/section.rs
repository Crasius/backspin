//! A headed part of a page: a quiet title with its tools at the end, and its children below.

use backspin_contract::view::{Kind, Look, Node};

use super::column::is_row;
use super::{Here, Nature, Widget, column, least_of_widest, widest};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look;
use crate::plain::Parts;
use crate::stage::{Paint, Stage};
use crate::view::View;

/// The title and the gap below it.
const HEAD: f32 = 26.0;

pub(crate) struct Section<'a> {
    pub title: &'a str,
}

impl Widget for Section<'_> {
    fn nature(&self, _: &Node) -> Nature {
        Nature::BLOCK
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        widest(view, on, at)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
    ) -> f32 {
        least_of_widest(view, on, at)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        width: f32,
    ) -> f32 {
        HEAD + column::stacked(view, on, at, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let Here { node, id, rect, .. } = here;
        head(view, on, (self.title, node, id), rect.with_bottom(rect.min.y + HEAD));
        column::column(view, on, (node, id), rect.with_top(rect.min.y + HEAD));
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Section { title: self.title.to_owned() }, parts.read()))
    }
}

fn head<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &mut S::Floor,
    (title, node, id): (&str, &'d Node, Id),
    rect: Rect,
) {
    // Over a card the title stands a little in from its edge; over anything else it stands on it.
    let first = node.children.iter().find(|child| !matches!(child.kind, Kind::Nothing));
    let is_over_card = first.is_some_and(|first| is_row(first) || matches!(first.kind, Kind::Card));
    let inset = if is_over_card { look::TITLE_INSET } else { 0.0 };
    let title = Paint::Title { text: title, rect: rect.with_left(rect.min.x + inset) };
    view.stage.paint(on, title);
    let mut right = rect.max.x;
    let middle = rect.min.y + (rect.height() - look::SMALL) / 2.0;
    for (at, tool) in node.tools.iter().enumerate().rev() {
        let id = id.with(("tool", at));
        let width = view.wide(on, tool, id);
        let height = view.high(on, tool, id, width);
        let place = Pos::new(right - width, middle - height / 2.0);
        view.draw(on, tool, id, Rect::sized(place, Size::new(width, height)));
        right -= width + view.own(node).gap[0].min(look::SMALL);
    }
}
