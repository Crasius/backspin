//! One of the app's icons.

use backspin_contract::view::{Icon as Name, Kind, Look, Node};

use super::{Here, Nature, Widget};
use crate::id::Id;
use crate::look;
use crate::plain::Parts;
use crate::stage::{Color, Paint, Role, Stage};
use crate::view::View;

pub(crate) struct Icon<'a>(pub &'a Name);

impl Widget for Icon<'_> {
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
        view.sides(node)[1].unwrap_or(look::ICON)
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
        _: f32,
    ) -> f32 {
        view.sides(node)[0].unwrap_or(look::ICON)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let look = &here.node.look;
        let rest = if look.is_muted { Color::Muted } else { Color::Control };
        let (center, side) = (here.rect.center(), here.rect.width().min(here.rect.height()));
        let color = Color::toned(look.tone, view.given.ink.map_or(rest, Color::Own));
        view.stage.paint(on, Paint::Icon { icon: self.0, center, side, color, may_be_sign: true });
        if here.owner.is_none() && !look.hint.is_empty() {
            view.stage.says(on, here.rect, Role::Picture, &look.hint);
        }
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Icon(self.0.clone()), Vec::new()))
    }
}
