//! Children side by side that go on in the next line.

use backspin_contract::view::{Kind, Look, Node};

use super::{Here, Nature, Widget, chip, least_of_widest, widest};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look;
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::{Long, View};

/// Lines of small pills stand a little wider apart than the pills in them.
const PILL_LINES: f32 = look::MEDIUM;

pub(crate) struct Wrap;

impl Widget for Wrap {
    fn nature(&self, _: &Node) -> Nature {
        Nature { gap: look::SMALL, ..Nature::BLOCK }
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        widest(view, on, at)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
    ) -> f32 {
        least_of_widest(view, on, at)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        width: f32,
    ) -> f32 {
        high(view, on, at, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        draw(view, on, (here.node, here.id), here.rect);
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Wrap, parts.read()))
    }
}

/// The height of the lines of `node` in a room `width` wide.
pub(crate) fn high<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    at: (&'d Node, Id),
    width: f32,
) -> f32 {
    let room = Rect::sized(Pos::new(0.0, 0.0), Size::new(width, 0.0));
    placed(view, on, at, room).1
}

pub(crate) fn draw<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &mut S::Floor,
    at: (&'d Node, Id),
    rect: Rect,
) {
    for (node, id, rect) in placed(view, on, at, rect).0 {
        view.draw(on, node, id, rect);
    }
}

/// The children of a wrap in `room`, each where it stands, and the height they take.
fn placed<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&'d Node, Id),
    room: Rect,
) -> (Vec<(&'d Node, Id, Rect)>, f32) {
    let own = view.own(node);
    let [gap, line_gap] = own.gap;
    let is_pills = node.children.iter().any(|child| chip::pill(child).is_some());
    let has_line_gap = own.room.as_deref().is_some_and(|own| own.gap.is_some());
    let line_gap = if is_pills && !has_line_gap { PILL_LINES } else { line_gap };
    let first = match own.height {
        Some(Long::Points(height)) if matches!(node.kind, Kind::Wrap) => height,
        _ => 0.0,
    };
    let mut placed: Vec<(&Node, Id, Rect)> = Vec::new();
    let (mut at, mut line_start, mut line) = (room.min, 0, first);
    let all = view.children(node, id).into_iter();
    for (child, id) in all.filter(|own| !matches!(own.0.kind, Kind::Spacer)) {
        let named = view.own(child);
        let width = match named.width {
            Some(long @ Long::Share(_)) => named.clamped(long.of(room.width())).floor(),
            _ => view.exactly_wide(on, child, id).min(room.width()),
        };
        let height = view.high(on, child, id, width);
        if at.x > room.min.x && at.x + width > room.max.x + 0.5 {
            centre_line(placed.get_mut(line_start..), line);
            line_start = placed.len();
            at = Pos::new(room.min.x, at.y + line + line_gap);
            line = 0.0;
        }
        placed.push((child, id, Rect::sized(at, Size::new(width, height))));
        at.x += width + gap;
        line = line.max(height);
    }
    centre_line(placed.get_mut(line_start..), line);
    (placed, at.y + line - room.min.y)
}

/// Centres a wrap's line on its height.
fn centre_line(line: Option<&mut [(&Node, Id, Rect)]>, height: f32) {
    for (_, _, rect) in line.into_iter().flatten() {
        *rect = rect.lower(((height - rect.height()) / 2.0).floor());
    }
}
