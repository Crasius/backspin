//! Words of the add-on, and the count of the wall's clips, which the app says.

use backspin_contract::view::{Kind, Look, Node, TextStyle};

use super::{Here, Nature, Widget};
use crate::id::Id;
use crate::look::{self, LEAST_WORDS};
use crate::plain::Parts;
use crate::stage::{Measured, Paint, Role, Said, Stage};
use crate::view::View;

/// Each stands in a line of words as wide as it is.
const NATURE: Nature = Nature { is_exact: true, ..Nature::BLOCK };

pub(crate) struct Text<'a> {
    pub text: &'a str,
    pub style: TextStyle,
}

impl Text<'_> {
    fn measure<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        look: &Look,
        width: f32,
    ) -> Measured {
        view.stage.measure(on, &look::words(self.text, self.style, look), width)
    }
}

impl Widget for Text<'_> {
    fn nature(&self, _: &Node) -> Nature {
        NATURE
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, _): (&'d Node, Id),
        _: bool,
    ) -> f32 {
        self.measure(view, on, &node.look, f32::INFINITY).size.x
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
        (node, _): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        self.measure(view, on, &node.look, width).size.y
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let is_heading =
            matches!(self.style, TextStyle::Title | TextStyle::Lead | TextStyle::Heading);
        let role = if is_heading { Role::Heading } else { Role::Words };
        let said = here.owner.map_or(Said::As(role), |owner| Said::By(owner.id));
        let words = look::words(self.text, self.style, &here.node.look);
        let is_centred = view.is_centred;
        view.stage.paint(on, Paint::Words { words, rect: here.rect, is_centred, said });
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Text { text: self.text.to_owned(), style: self.style }, Vec::new()))
    }
}

pub(crate) struct ShownCount;

impl ShownCount {
    const STYLE: TextStyle = TextStyle::Body;
}

impl Widget for ShownCount {
    fn nature(&self, _: &Node) -> Nature {
        NATURE
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        is_exact: bool,
    ) -> f32 {
        let text = view.stage.shown_count();
        Text { text: &text, style: Self::STYLE }.wide(view, on, at, is_exact)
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
        at: (&'d Node, Id),
        width: f32,
    ) -> f32 {
        let text = view.stage.shown_count();
        Text { text: &text, style: Self::STYLE }.high(view, on, at, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let text = view.stage.shown_count();
        Text { text: &text, style: Self::STYLE }.draw(view, on, here);
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        // No wall stands beside a picture.
        None
    }
}

/// The size of a text's letters and how far below its top its line is written, when it is one line:
/// what the texts of a row are put on one line by. `None` for what is no text.
pub(crate) fn line<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    node: &Node,
    width: f32,
) -> Option<(TextStyle, f32)> {
    let style = style(node)?;
    let look = &node.look;
    let own = if let Kind::Text { text, .. } = &node.kind {
        Text { text, style }.measure(view, on, look, width)
    } else {
        let text = view.stage.shown_count();
        Text { text: &text, style }.measure(view, on, look, width)
    };
    (own.lines == 1).then_some((style, own.baseline))
}

/// The style of a node that is a text.
pub(crate) const fn style(node: &Node) -> Option<TextStyle> {
    match &node.kind {
        Kind::Text { style, .. } => Some(*style),
        Kind::ShownCount => Some(ShownCount::STYLE),
        _ => None,
    }
}

/// From the smallest letters to the largest.
pub(crate) const fn rank(style: TextStyle) -> u8 {
    match style {
        TextStyle::Small => 0,
        TextStyle::Body => 1,
        TextStyle::Label => 2,
        TextStyle::Heading => 3,
        TextStyle::Lead => 4,
        TextStyle::Title => 5,
        TextStyle::Display => 6,
    }
}
