//! A code to scan.

use backspin_contract::view::{Kind, Look, Node};

use super::{Here, Nature, Widget};
use crate::id::Id;
use crate::plain::Parts;
use crate::stage::{Paint, Stage};
use crate::view::View;

/// Its side where the view gives none.
const SIDE: f32 = 200.0;

pub(crate) struct Qr<'a>(pub &'a str);

impl Qr<'_> {
    fn side([width, height]: [Option<f32>; 2], room: f32) -> f32 {
        width.or(height).unwrap_or(SIDE).min(room)
    }
}

impl Widget for Qr<'_> {
    fn nature(&self, _: &Node) -> Nature {
        Nature { is_block: false, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        _: &S::Floor,
        (node, _): (&'d Node, Id),
        _: bool,
    ) -> f32 {
        Self::side(view.sides(node), f32::INFINITY)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        _: &S::Floor,
        (node, _): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        Self::side(view.sides(node), width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let (rect, id, name) = (here.rect, here.id, here.node.look.hint.as_str());
        view.stage.paint(on, Paint::Code { data: self.0, rect, id, name });
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        // Nobody scans it in a video.
        None
    }
}
