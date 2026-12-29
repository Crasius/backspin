//! A line between two parts, across the room it gets.

use backspin_contract::view::{Kind, Look, Node};

use super::{Here, InCard, Nature, Widget};
use crate::geometry::Pos;
use crate::id::Id;
use crate::plain::Parts;
use crate::stage::{Color, Paint, Stage};
use crate::view::View;

pub(crate) struct Divider;

impl Widget for Divider {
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
        0.0
    }

    fn least<'d, S: Stage<'d>>(&self, _: &mut View<'d, S>, _: &S::Floor, _: (&'d Node, Id)) -> f32 {
        0.0
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        _: (&'d Node, Id),
        _: f32,
    ) -> f32 {
        1.0
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let (rect, y) = (here.rect, here.rect.center().y);
        let (from, to) = (Pos::new(rect.min.x, y), Pos::new(rect.max.x, y));
        view.stage.paint(on, Paint::Line { from, to, color: Color::Line });
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Divider, Vec::new()))
    }
}
