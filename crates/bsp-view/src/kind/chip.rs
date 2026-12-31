//! A small rounded word. One that can be taken out, and one with a plus that is clicked to take what
//! it says, are controls of the app ([`Pill`]); any other is a word on a tint.

use backspin_contract::view::{Icon, Kind, Look, Node, On};

use super::{Here, Nature, Stands, Widget};
use crate::id::Id;
use crate::plain::Parts;
use crate::stage::{Paint, Stage};
use crate::view::View;

/// A chip a user does something with (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pill<'n> {
    /// Has a cross that takes it out.
    Tag(&'n str),
    Suggestion(&'n str),
}

/// The control a chip is, `None` for any other node.
pub fn pill(node: &Node) -> Option<Pill<'_>> {
    let Kind::Chip { text, icon } = &node.kind else { return None };
    if node.action(On::Remove).is_some() {
        return Some(Pill::Tag(text));
    }
    let is_offered = icon.as_ref().is_some_and(|icon| *icon == Icon::PLUS);
    (is_offered && node.action(On::Click).is_some()).then_some(Pill::Suggestion(text))
}

pub(crate) struct Chip<'a> {
    pub text: &'a str,
    pub icon: Option<&'a Icon>,
}

impl Widget for Chip<'_> {
    fn nature(&self, node: &Node) -> Nature {
        let is_control = pill(node).is_some();
        let stands = if is_control { Stands::Control } else { Stands::Bare };
        let hugs = is_control;
        Nature { is_block: false, is_exact: is_control, hugs, stands, ..Nature::BLOCK }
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
        view.wide(on, node, id)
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
        let Here { node, id, rect, owner, .. } = here;
        if pill(node).is_some() {
            return S::own(view, on, node, id, rect);
        }
        let is_marked = node.look.is_selected || owner.is_some_and(|owner| owner.is_hovered);
        let (text, icon, tone) = (self.text, self.icon, node.look.tone);
        view.stage.paint(on, Paint::Chip { text, icon, tone, rect, is_marked });
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Chip { text: self.text.to_owned(), icon: self.icon.cloned() }, Vec::new()))
    }
}
