//! Two halves of a page of settings, below each other where one would get too narrow.

use backspin_contract::view::{Kind, Look, Node};

use super::{Here, Nature, Widget, least_of_widest};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look::{HALVES, HALVES_BELOW};
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::{View, child_id};

pub(crate) struct Columns {
    /// The least width of a half.
    pub least: f32,
}

/// The two halves of `node`, those that are there: the first keeps to its half without the second.
fn halves(node: &Node, id: Id) -> [Option<(&Node, Id)>; 2] {
    [0, 1].map(|at| {
        let half = node.children.get(at).filter(|half| !matches!(half.kind, Kind::Nothing));
        half.map(|half| (half, child_id((node, id), half, at)))
    })
}

impl Columns {
    /// The width at which the halves stand beside each other.
    const fn both(&self) -> f32 {
        2.0 * self.least + HALVES
    }

    /// Where the halves stand below `top` in `width`, each with its height, and how high all is.
    fn places<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        (top, width): (Pos, f32),
    ) -> (Vec<(&'d Node, Id, Rect)>, f32) {
        let is_split = width >= self.both();
        let own = if is_split { (width - HALVES) / 2.0 } else { width };
        let (mut all, mut below) = (Vec::with_capacity(2), 0.0_f32);
        for (at, half) in halves(node, id).into_iter().enumerate() {
            let Some((half, id)) = half else { continue };
            let height = view.high(on, half, id, own);
            let place = if is_split {
                Pos::new(if at == 0 { top.x } else { top.x + own + HALVES }, top.y)
            } else {
                Pos::new(top.x, top.y + if below > 0.0 { below + HALVES_BELOW } else { 0.0 })
            };
            below = below.max(place.y - top.y + height);
            all.push((half, id, Rect::sized(place, Size::new(own, height))));
        }
        (all, below)
    }
}

impl Widget for Columns {
    fn nature(&self, _: &Node) -> Nature {
        Nature::BLOCK
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        _: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        self.both()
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
        self.places(view, on, at, (Pos::new(0.0, 0.0), width)).1
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let Here { node, id, rect, .. } = here;
        for (half, id, rect) in self.places(view, on, (node, id), (rect.min, rect.width())).0 {
            view.draw(on, half, id, rect);
        }
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Columns { least: self.least }, parts.read()))
    }
}
