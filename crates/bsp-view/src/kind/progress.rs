//! How far something is.

use backspin_contract::view::{Kind, Look, Node};

use super::{Here, InCard, Nature, Widget};
use crate::geometry::{Rect, Size};
use crate::id::Id;
use crate::look::{self, LEAST_WORDS};
use crate::plain::Parts;
use crate::stage::{Paint, Stage};
use crate::view::View;

/// How high the bar is, and how wide it likes to be.
const BAR: Size = Size::new(look::BAR, 6.0);

pub(crate) struct Progress(pub Option<f32>);

impl Widget for Progress {
    fn nature(&self, _: &Node) -> Nature {
        Nature { in_card: InCard::Between, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        _: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        BAR.x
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
        BAR.y
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let rect = Rect::around(here.rect.center(), Size::new(here.rect.width(), BAR.y));
        let (name, color) = (here.node.look.said(), view.given.ink);
        view.stage.paint(on, Paint::Bar { part: self.0, rect, name, color });
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        // One that only runs has no place in a picture that stands still.
        self.0.map(|part| (Kind::Progress(Some(part)), Vec::new()))
    }
}
