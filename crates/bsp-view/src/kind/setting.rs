//! A line of a settings page, and what stands beside such lines in their card: numbers in even
//! columns, how far something is, how much of something is used ([`Reading`]), a line about the rows
//! above it ([`Message`]). In a column they are the rows of the one card their neighbours share
//! ([`super::column`]), which the painter draws as its own settings pages have it.

use backspin_contract::view::{Kind, Look, Node, TextStyle};

use super::{Here, InCard, Nature, Widget, column};
use crate::id::Id;
use crate::look::{self, APP_PART};
use crate::plain::{Parts, text};
use crate::stage::Stage;
use crate::view::View;

pub(crate) struct Setting<'a> {
    pub label: &'a str,
}

impl Widget for Setting<'_> {
    fn nature(&self, _: &Node) -> Nature {
        Nature { in_card: InCard::Row, ..Nature::BLOCK }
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

/// Numbers and bars, which alone are a card of one row.
pub(crate) struct Reading;

impl Widget for Reading {
    fn nature(&self, _: &Node) -> Nature {
        Nature { in_card: InCard::Row, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        _: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        APP_PART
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
        S::settings_high(view, on, &[at], width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        S::settings(view, on, &[(here.node, here.id)], here.rect);
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        None
    }
}

/// A line about what stands above it, with a way to mend it at its end.
pub(crate) struct Message;

impl Widget for Message {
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
        APP_PART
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
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        S::own_high(view, on, node, id, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        S::own(view, on, here.node, here.id, here.rect);
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        None
    }
}
