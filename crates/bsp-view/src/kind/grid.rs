//! Cells of one width, as many beside each other as have room.

use backspin_contract::view::{Kind, Look, Node};

use super::{Here, Nature, Widget, column, least_of_widest, widest};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look::LEAST_BLOCK;
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::{View, children, gap, gaps};

pub(crate) struct Grid {
    pub columns: u16,
}

impl Grid {
    /// The columns in `room`, and a cell's width: a grid with less room has fewer.
    fn cells(&self, room: f32, gap: f32) -> (usize, f32) {
        let cell = |columns: u16| (room - f32::from(columns - 1) * gap) / f32::from(columns);
        let mut columns = self.columns.max(1);
        while columns > 1 && cell(columns) < LEAST_BLOCK {
            columns -= 1;
        }
        (usize::from(columns), cell(columns).max(0.0).floor())
    }
}

impl Widget for Grid {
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
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        let (columns, cell) = self.cells(width, gap(node));
        let all: Vec<f32> =
            children(node, id).map(|(at, id)| view.high(on, at, id, cell)).collect();
        let rows = all.chunks(columns);
        let gaps = gaps(rows.len(), gap(node));
        rows.map(|row| row.iter().copied().fold(0.0, f32::max)).sum::<f32>() + gaps
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let Here { node, id, rect, .. } = here;
        let gap = gap(node);
        let (columns, width) = self.cells(rect.width(), gap);
        let all: Vec<(&Node, Id)> = children(node, id).collect();
        let mut top = rect.min.y;
        for line in all.chunks(columns) {
            let high = |(at, id): &(&'d Node, Id)| view.high(on, at, *id, width);
            let height = line.iter().map(high).fold(0.0, f32::max);
            let mut left = rect.min.x;
            for (child, id) in line {
                let (offset, own) = column::across(view, on, node.look.align, (child, *id), width);
                // Cards beside each other are as high as the highest.
                let is_card = matches!(child.kind, Kind::Card);
                let own_height = if is_card { height } else { view.high(on, child, *id, own) };
                let at = Pos::new(left + offset, top);
                view.draw(on, child, *id, Rect::sized(at, Size::new(own, own_height)));
                left += width + gap;
            }
            top += height + gap;
        }
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Grid { columns: self.columns }, parts.read()))
    }
}
