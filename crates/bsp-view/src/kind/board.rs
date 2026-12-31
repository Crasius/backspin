//! Parts the user moves and sizes. It is as large as a drawing of its size; what the hand does and
//! what is drawn is the painter's, by the arithmetic of [`crate::board`].

use backspin_contract::view::{Kind, Look, Node};

use super::{Here, Nature, Widget, drawing};
use crate::id::Id;
use crate::look::LEAST_WORDS;
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::View;

pub(crate) struct Board {
    pub size: [f32; 2],
}

impl Widget for Board {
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
        drawing::fitted(view, node, self.size, f32::INFINITY).x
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
        view: &mut View<'d, S>,
        _: &S::Floor,
        (node, _): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        drawing::fitted(view, node, self.size, width).y
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        S::own(view, on, here.node, here.id, here.rect);
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        None
    }
}
