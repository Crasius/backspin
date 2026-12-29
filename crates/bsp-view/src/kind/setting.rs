//! A line of a settings page. In a column it is a row of the one card its neighbours share
//! ([`super::column`]), which the painter draws as its own settings pages have it.

use backspin_contract::view::{Kind, Look, Node, TextStyle};

use super::{Here, Nature, Widget, column};
use crate::id::Id;
use crate::look;
use crate::plain::{Parts, text};
use crate::stage::Stage;
use crate::view::View;

pub(crate) struct Setting<'a> {
    pub label: &'a str,
}

impl Widget for Setting<'_> {
    fn nature(&self, _: &Node) -> Nature {
        Nature::BLOCK
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        _: bool,
    ) -> f32 {
        S::own_wide(view, on, node, id)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id).min(look::LEAST_BLOCK)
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
        column::column(view, on, (here.node, here.id), here.rect);
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        let label = [text(self.label, TextStyle::Label), Kind::Spacer.into()];
        Some((Kind::Row, label.into_iter().chain(parts.read()).collect()))
    }
}
