//! A big number over what it counts.

use backspin_contract::view::{Kind, Letters as Set, Look, Node, TextStyle};

use super::{Here, Nature, Widget};
use crate::geometry::{Rect, Size};
use crate::id::Id;
use crate::paint::surface::Rgba;
use crate::plain::Parts;
use crate::stage::{Color, Letters, Paint, Role, Said, Stage, Words};
use crate::view::View;

/// Between the number and its words.
const GAP: f32 = 2.0;

pub(crate) struct Stat<'a> {
    pub value: &'a str,
    pub label: &'a str,
}

impl<'a> Stat<'a> {
    fn lines(&self, look: &Look, (set, ink): (Set, Option<Rgba>)) -> [Words<'a>; 2] {
        let line = |text, letters, color| Words::of(text, letters, color);
        let rest = ink.map_or(Color::Text, Color::Own);
        [
            Words { set, ..line(self.value, Letters::Figure, Color::toned(look.tone, rest)) },
            line(self.label, Letters::Style(TextStyle::Small), Color::Muted),
        ]
    }

    fn sizes<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        look: &Look,
        width: f32,
    ) -> [Size; 2] {
        let given = (view.given.set, view.given.ink);
        self.lines(look, given).map(|words| view.stage.measure(on, &words, width).size)
    }
}

impl Widget for Stat<'_> {
    fn nature(&self, _: &Node) -> Nature {
        Nature { is_block: false, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, _): (&'d Node, Id),
        _: bool,
    ) -> f32 {
        let [value, label] = self.sizes(view, on, &node.look, f32::INFINITY);
        value.x.max(label.x)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
    ) -> f32 {
        super::least_of_widest(view, on, at)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, _): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        let [value, label] = self.sizes(view, on, &node.look, width);
        value.y + GAP + label.y
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let (look, rect) = (&here.node.look, here.rect);
        view.stage.says(on, rect, Role::Words, &format!("{} {}", self.value, self.label));
        let sizes = self.sizes(view, on, look, rect.width());
        let mut top = rect.min.y;
        let given = (view.given.set, view.given.ink);
        for (words, size) in self.lines(look, given).into_iter().zip(sizes) {
            let rect = Rect::sized(rect.with_top(top).min, Size::new(rect.width(), size.y));
            let is_centred = view.is_centred;
            view.stage.paint(on, Paint::Words { words, rect, is_centred, said: Said::Not });
            top += size.y + GAP;
        }
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        let (value, label) = (self.value.to_owned(), self.label.to_owned());
        Some((Kind::Stat { value, label }, Vec::new()))
    }
}
