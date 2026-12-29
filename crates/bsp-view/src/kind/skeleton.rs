//! The place of content that is on its way.

use backspin_contract::view::{Kind, Look, Node};

use super::{Here, Nature, Widget};
use crate::geometry::Size;
use crate::id::Id;
use crate::look::{CONTROL, LEAST_WORDS};
use crate::plain::Parts;
use crate::stage::{Paint, Round, Stage};
use crate::view::View;

/// Without a size: a line of text.
const LINE: Size = Size::new(160.0, 16.0);

pub(crate) struct Skeleton;

impl Widget for Skeleton {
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
        LINE.x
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
        _: (&'d Node, Id),
        _: f32,
    ) -> f32 {
        LINE.y
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let rect = here.rect;
        let round = if here.node.look.is_round {
            Round::Full
        } else if rect.height() > CONTROL {
            Round::Medium
        } else {
            Round::Small
        };
        view.stage.paint(on, Paint::Skeleton { rect, round });
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        None
    }
}
