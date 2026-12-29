//! Children over each other: blocks fill the room, anything else stands in the corner or the
//! middle its own alignment names.

use backspin_contract::view::{Align, Kind, Look, Node};

use super::{Here, Nature, Widget, least_of_widest, widest};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look;
use crate::plain::Parts;
use crate::stage::Stage;
use crate::view::{View, children, is_block};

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
        children(node, id).map(|(at, id)| view.high(on, at, id, width)).fold(0.0, f32::max)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let rect = here.rect;
        for (child, id) in children(here.node, here.id) {
            let align = child.look.align;
            if is_block(child) && !matches!(align, Align::Center | Align::End) {
                view.draw(on, child, id, rect);
                continue;
            }
            let width = view.wide(on, child, id).min(rect.width());
            let height = view.high(on, child, id, width).min(rect.height());
            let part = look::before(align);
            let left = ((rect.width() - width) * part).floor();
            let top = ((rect.height() - height) * part).floor();
            let at = Pos::new(rect.min.x + left, rect.min.y + top);
            view.draw(on, child, id, Rect::sized(at, Size::new(width, height)));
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
