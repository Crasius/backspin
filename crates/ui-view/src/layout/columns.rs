//! Two halves of a page of settings, as the app's own pages stand (`ui_widgets::layout::page`).

use backspin_contract::view::{Kind, Node};
use egui::{Id, Rect, Ui, pos2, vec2};
use ui_widgets::layout::page::{COLUMN_GAP, LINE_GAP, two_columns};

use super::{child_id, draw, high};
use crate::painter::Drawer;

/// The two halves of `node`, those that are there.
fn halves(node: &Node, id: Id) -> [Option<(&Node, Id)>; 2] {
    [0, 1].map(|at| {
        let half = node.children.get(at).filter(|half| half.kind != Kind::Nothing);
        half.map(|half| (half, child_id(half, id, at)))
    })
}

/// Where the halves stand below `top` in `width`, each with its height, and how high all is.
fn places<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    (node, id): (&'d Node, Id),
    (least, top, width): (f32, egui::Pos2, f32),
) -> (Vec<(&'d Node, Id, Rect)>, f32) {
    let is_split = width >= two_columns(least);
    let own = if is_split { (width - COLUMN_GAP) / 2.0 } else { width };
    let (mut all, mut below) = (Vec::with_capacity(2), 0.0_f32);
    for (at, half) in halves(node, id).into_iter().enumerate() {
        let Some((half, id)) = half else { continue };
        let height = high(d, ui, half, id, own);
        let at = if is_split {
            pos2(if at == 0 { top.x } else { top.x + own + COLUMN_GAP }, top.y)
        } else {
            pos2(top.x, top.y + if below > 0.0 { below + LINE_GAP } else { 0.0 })
        };
        below = below.max(at.y - top.y + height);
        all.push((half, id, Rect::from_min_size(at, vec2(own, height))));
    }
    (all, below)
}

pub(super) fn height<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    node: &'d Node,
    id: Id,
    (least, width): (f32, f32),
) -> f32 {
    places(d, ui, (node, id), (least, pos2(0.0, 0.0), width)).1
}

pub(super) fn show<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &mut Ui,
    node: &'d Node,
    id: Id,
    (least, rect): (f32, Rect),
) {
    for (half, id, rect) in places(d, ui, (node, id), (least, rect.min, rect.width())).0 {
        draw(d, ui, half, id, rect);
    }
}
