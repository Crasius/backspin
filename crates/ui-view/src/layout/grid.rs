//! Cells of one width, as many beside each other as have room.

use backspin_contract::view::{Kind, Node};
use egui::{Id, Rect, Ui, pos2, vec2};

use super::column::across;
use super::{children, draw, high};
use crate::look;
use crate::painter::Drawer;

/// The narrowest cell of a grid; a grid with less room has fewer columns.
pub(super) const CELL_MIN: f32 = 140.0;

/// The columns a grid has in `room`, and a cell's width.
pub(super) fn grid(columns: u16, room: f32, gap: f32) -> (usize, f32) {
    let cell = |columns: u16| (room - f32::from(columns - 1) * gap) / f32::from(columns);
    let mut columns = columns.max(1);
    while columns > 1 && cell(columns) < CELL_MIN {
        columns -= 1;
    }
    (usize::from(columns), cell(columns).max(0.0).floor())
}

pub(super) fn cells<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &mut Ui,
    node: &'d Node,
    id: Id,
    (rect, columns): (Rect, u16),
) {
    let gap = look::gap(node);
    let (columns, width) = grid(columns, rect.width(), gap);
    let all: Vec<(&Node, Id)> = children(node, id).collect();
    let mut top = rect.top();
    for line in all.chunks(columns) {
        let height = line.iter().map(|(at, id)| high(d, ui, at, *id, width)).fold(0.0, f32::max);
        let mut left = rect.left();
        for (child, id) in line {
            let (offset, own) = across(d, ui, node.look.align, (child, *id), width);
            let at = pos2(left + offset, top);
            let is_card = matches!(child.kind, Kind::Card);
            let own_height = if is_card { height } else { high(d, ui, child, *id, own) };
            draw(d, ui, child, *id, Rect::from_min_size(at, vec2(own, own_height)));
            left += width + gap;
        }
        top += height + gap;
    }
}
