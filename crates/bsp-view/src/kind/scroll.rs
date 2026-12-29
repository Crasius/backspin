//! Children below each other that scroll when they are higher than the room, beside the gutter of
//! the bar.

use backspin_contract::view::{Kind, Look, Node};

use super::{Gives, Here, Nature, Widget, column, least_of_widest, widest};
use crate::id::Id;
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::{View, pad};

pub(crate) struct Scroll;

impl Widget for Scroll {
    fn nature(&self, _: &Node) -> Nature {
        Nature { gives: Gives::Way, ..Nature::BLOCK }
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
        column::stacked(view, on, at, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let Here { node, id, rect, .. } = here;
        let pad = pad(node);
        // Its pad scrolls with what is in it.
        let room = rect.shrink(-pad);
        let high = |view: &mut View<'d, S>, on: &S::Floor, width: f32| {
            let inner = (width - 2.0 * pad).max(0.0);
            column::stacked(view, on, (node, id), inner) + 2.0 * pad
        };
        S::scroll(view, on, id, room, high, |view, on, rect| {
            column::column(view, on, (node, id), rect.shrink(pad));
        });
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Scroll, parts.read()))
    }
}
