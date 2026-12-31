//! Children over each other: blocks fill the room, anything else stands in the corner or the
//! middle its own alignment names, or at the shares of the room its paint names, where the hand and
//! the values in the app can move it.

use backspin_contract::view::{Align, Kind, Look, Node};

use super::{Here, Nature, Widget, least_of_widest, widest};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look;
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::{Long, View, stands};

pub(crate) struct Stack;

impl Widget for Stack {
    fn nature(&self, _: &Node) -> Nature {
        Nature::BLOCK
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
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        let all = view.children(node, id).into_iter();
        let high = |(at, id): (&'d Node, Id)| {
            let own = view.own(at);
            // One that names a width is as high as it is at that.
            let width = own.width.map_or(width, |long| own.clamped(long.of(width)));
            view.high(on, at, id, width)
        };
        all.map(high).fold(0.0, f32::max)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let rect = here.rect;
        for (child, id) in view.children(here.node, here.id) {
            let own = view.own(child);
            let align = stands(&own, child.look.align);
            let at = view.stands_at(child);
            let has_size = own.width.is_some() || own.height.is_some();
            // What has a place of its own in it is as large as it needs.
            let is_placed = at.is_some() || matches!(align, Align::Center | Align::End);
            let fills = view.is_block(child) && !is_placed;
            if fills && !has_size {
                view.draw(on, child, id, rect);
                continue;
            }
            let named = own.width.map(|width| own.clamped(width.of(rect.width())));
            let width = match named {
                Some(width) => width,
                None if fills => rect.width(),
                None => view.wide(on, child, id).min(rect.width()),
            };
            let height = match own.height {
                Some(long @ Long::Share(_)) => long.of(rect.height()),
                Some(Long::Points(height)) => height,
                None if fills => rect.height(),
                None => view.high(on, child, id, width).min(rect.height()),
            };
            let (whole, size) = ([rect.width(), rect.height()], [width, height]);
            let [left, top] = [0, 1].map(|axis| match at {
                Some((at, by)) => whole[axis] * at[axis] - size[axis] * by[axis],
                None => ((whole[axis] - size[axis]) * look::before(align)).floor(),
            });
            let at = Pos::new(rect.min.x + left, rect.min.y + top);
            let was_centred = std::mem::replace(&mut view.is_centred, align == Align::Center);
            view.draw(on, child, id, Rect::sized(at, Size::new(width, height)));
            view.is_centred = was_centred;
        }
    }

    fn plain(&self, look: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        // A picture's stack says for all it holds where it stands; what fills it keeps doing so.
        let mut own = parts.read();
        if matches!(look.align, Align::Center | Align::End) {
            let fills = |part: &Node| matches!(part.kind, Kind::Picture(_) | Kind::Drawing(_));
            for part in own.iter_mut().filter(|part| !fills(part)) {
                if part.look.align == Align::Auto {
                    part.look.align = look.align;
                }
            }
        }
        Some((Kind::Stack, own))
    }
}
