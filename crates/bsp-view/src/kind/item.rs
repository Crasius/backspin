//! A line of a list or a tree, with the lines it folds below it: the painter's own, which hands
//! those back to the view.

use backspin_contract::view::{Icon, Kind, Look, Node, TextStyle};

use super::{Gives, Here, Nature, Stands, Widget};
use crate::id::Id;
use crate::look::LEAST_WORDS;
use crate::plain::{Parts, icon, muted, text};
use crate::stage::Stage;
use crate::view::View;

pub(crate) struct Item<'a> {
    pub label: &'a str,
    pub icon: Option<&'a Icon>,
    pub trailing: &'a str,
}

impl Widget for Item<'_> {
    fn nature(&self, _: &Node) -> Nature {
        // What it has folded away gives no room.
        Nature { stands: Stands::Line, gives: Gives::AsItIs, ..Nature::BLOCK }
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
        view.wide(on, node, id).min(LEAST_WORDS)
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

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        let mut line: Vec<Node> = self.icon.iter().map(|own| icon(own)).collect();
        line.push(text(self.label, TextStyle::Label));
        if !self.trailing.is_empty() {
            line.push(Kind::Spacer.into());
            line.push(muted(text(self.trailing, TextStyle::Small)));
        }
        let line = Node { children: line, ..Kind::Row.into() };
        Some((Kind::Column, std::iter::once(line).chain(parts.read()).collect()))
    }
}

/// Whether one of the lines in `parent` has something to fold.
pub fn has_carets(parent: &Node) -> bool {
    parent.children.iter().any(folds)
}

/// Whether a node is a line with something to fold.
pub(crate) fn folds(node: &Node) -> bool {
    matches!(node.kind, Kind::Item { .. }) && node.children.iter().any(|own| !own.kind.is_nothing())
}
