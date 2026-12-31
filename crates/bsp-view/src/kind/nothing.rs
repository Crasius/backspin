//! What takes no room of its own: nothing at all, and what pushes its neighbours apart
//! (`crate::view::View::grows`).

use backspin_contract::view::{Kind, Look, Node};

use super::{Here, InCard, Nature, Widget};
use crate::id::Id;
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::View;

pub(crate) struct Nothing;

impl Widget for Nothing {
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
        0.0
    }

    fn draw<'d, S: Stage<'d>>(&self, _: &mut View<'d, S>, _: &mut S::Floor, _: Here<'d>) {}

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        None
    }
}

pub(crate) struct Spacer;

impl Widget for Spacer {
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
        0.0
    }

    fn draw<'d, S: Stage<'d>>(&self, _: &mut View<'d, S>, _: &mut S::Floor, _: Here<'d>) {}

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Spacer, Vec::new()))
    }
}
