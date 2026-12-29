//! Nothing here yet, as the app's own pages say it: a mark, a line, a sentence and the ways out, from
//! the left, or in the middle where the view centres.

use backspin_contract::view::{Align, Icon, Kind, Look, Node, TextStyle};

use super::{Here, Nature, Widget};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look::{self, EMPTY_ICON, EMPTY_MARK as MARK, EMPTY_TOP as TOP, LEAST_BLOCK};
use crate::plain::Parts;
use crate::stage::{Color, Letters, Paint, Role, Said, Stage, Words};
use crate::view::{View, children};

/// Between the parts.
const GAP: f32 = look::MEDIUM;
/// The widest the sentence runs.
const WIDTH: f32 = 560.0;

pub(crate) struct Empty<'a> {
    pub icon: &'a Icon,
    pub title: &'a str,
    pub text: &'a str,
}

impl<'a> Empty<'a> {
    fn lines(&self) -> [Words<'a>; 2] {
        let line = |text, letters, color| Words {
            text,
            letters,
            is_strong: false,
            is_one_line: false,
            color,
        };
        [
            line(self.title, Letters::Style(TextStyle::Lead), Color::Text),
            line(self.text, Letters::Style(TextStyle::Body), Color::Muted),
        ]
    }

    fn sizes<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        width: f32,
    ) -> [Size; 2] {
        self.lines().map(|words| view.stage.measure(on, &words, width.min(WIDTH)).size)
    }
}

/// The ways out in one row: how wide and how high.
fn ways<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&'d Node, Id),
) -> Size {
    let mut size = Size::default();
    for (child, id) in children(node, id) {
        let width = view.wide(on, child, id);
        let gap = if size.x > 0.0 { GAP } else { 0.0 };
        size = Size::new(size.x + gap + width, size.y.max(view.high(on, child, id, width)));
    }
    size
}

impl Widget for Empty<'_> {
    fn nature(&self, _: &Node) -> Nature {
        Nature::BLOCK
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        _: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        let [title, text] = self.sizes(view, on, f32::INFINITY);
        title.x.max(text.x)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id).min(LEAST_BLOCK)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        let [title, text] = self.sizes(view, on, width);
        let own = TOP + MARK + GAP + title.y + GAP + text.y;
        if children(node, id).next().is_some() {
            own + GAP + ways(view, on, (node, id)).y
        } else {
            own
        }
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let Here { node, id, rect, .. } = here;
        let is_centred = view.is_centred || node.look.align == Align::Center;
        let x = |width: f32| if is_centred { rect.center().x - width / 2.0 } else { rect.min.x };
        let mark = Rect::sized(Pos::new(x(MARK), rect.min.y + TOP), Size::square(MARK));
        let center = mark.center();
        view.stage.paint(on, Paint::Disc { center, radius: MARK / 2.0, color: Color::Raise });
        view.stage.paint(
            on,
            Paint::Icon {
                icon: self.icon,
                center,
                side: EMPTY_ICON,
                color: Color::Muted,
                may_be_sign: false,
            },
        );
        let sizes = self.sizes(view, on, rect.width());
        let mut top = mark.max.y + GAP;
        let spoken = Rect::sized(
            Pos::new(rect.min.x, top),
            Size::new(rect.width(), sizes[0].y + GAP + sizes[1].y),
        );
        view.stage.says(on, spoken, Role::Words, &format!("{}. {}", self.title, self.text));
        let room = rect.width().min(WIDTH);
        for (words, size) in self.lines().into_iter().zip(sizes) {
            let rect = Rect::sized(Pos::new(x(room), top), Size::new(room, size.y));
            view.stage.paint(on, Paint::Words { words, rect, is_centred, said: Said::Not });
            top += size.y + GAP;
        }
        let ways = ways(view, on, (node, id));
        let mut left = x(ways.x);
        for (child, id) in children(node, id) {
            let own = view.wide(on, child, id);
            let place = Rect::sized(Pos::new(left, top), Size::new(own, ways.y));
            view.draw(on, child, id, place);
            left += own + GAP;
        }
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        let (icon, title, text) = (self.icon.clone(), self.title.to_owned(), self.text.to_owned());
        Some((Kind::Empty { icon, title, text }, parts.read()))
    }
}
