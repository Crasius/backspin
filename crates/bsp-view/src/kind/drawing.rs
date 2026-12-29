//! Shapes of the add-on's own, which keep their proportions.

use backspin_contract::drawing::Drawing as Shapes;
use backspin_contract::view::{Kind, Look, Node};

use super::{Here, Nature, Widget};
use crate::geometry::Size;
use crate::id::Id;
use crate::look::LEAST_WORDS;
use crate::plain::Parts;
use crate::stage::{Paint, Role, Stage};
use crate::view::View;

pub(crate) struct Drawing<'a>(pub &'a Shapes);

impl Widget for Drawing<'_> {
    fn nature(&self, _: &Node) -> Nature {
        Nature { is_block: false, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        (node, _): (&'d Node, Id),
        _: bool,
    ) -> f32 {
        fitted(&node.look, self.0.size, f32::INFINITY).x
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id).min(LEAST_WORDS)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        (node, _): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        fitted(&node.look, self.0.size, width).y
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let hint = &here.node.look.hint;
        if !hint.is_empty() {
            view.stage.says(on, here.rect, Role::Picture, hint);
        }
        view.stage.paint(on, Paint::Drawing { drawing: self.0, rect: here.rect });
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Drawing(self.0.clone()), Vec::new()))
    }
}

/// The size of something that is `size` large by itself and keeps its shape, in a room `width` wide.
pub(crate) fn fitted(look: &Look, [own, high]: [f32; 2], width: f32) -> Size {
    let own = if own > 0.0 { Size::new(own, high) } else { Size::square(1.0) };
    match (look.width, look.height) {
        (Some(width), None) => own.times(width / own.x),
        (None, Some(height)) => own.times(height / own.y.max(1.0)),
        _ if look.grow > 0.0 && width.is_finite() => own.times(width / own.x),
        _ if own.x > width => own.times(width / own.x),
        _ => own,
    }
}
