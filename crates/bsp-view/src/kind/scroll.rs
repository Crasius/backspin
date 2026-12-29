//! Children below each other that scroll when they are higher than the room, beside the gutter of
//! the bar; or beside each other, across.

use backspin_contract::view::{Axis, Kind, Look, Node};

use super::{Gives, Here, Nature, Widget, column, least_of_widest, widest};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::plain::Parts;
use crate::stage::{Scrolled, Stage};
use crate::view::{View, gaps};

pub(crate) struct Scroll;

impl Widget for Scroll {
    fn nature(&self, _: &Node) -> Nature {
        Nature { gives: Gives::Way, ..Nature::BLOCK }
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
        column::stacked(view, on, at, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let Here { node, id, rect, .. } = here;
        let own = view.own(node);
        let (pad, rest) = (own.pad, own.gap);
        let how = own.room.as_deref().and_then(|own| own.scrolls).unwrap_or_default();
        // Its pad scrolls with what is in it.
        let room = rect.inset(pad.back());
        let stops_id = id.with("stops");
        let stops = if how.snaps {
            view.stage.recall::<Vec<f32>>(on, stops_id).unwrap_or_default()
        } else {
            Vec::new()
        };
        let scroll = Scrolled { id, rect: room, how, stops: &stops };
        let long = |view: &mut View<'d, S>, on: &S::Floor, width: f32| {
            if how.way == Axis::Across {
                let gap = |all: usize| gaps(all, rest[0]);
                let all = view.children(node, id);
                let count = all.len();
                let wide: f32 = all.into_iter().map(|(at, id)| view.wide(on, at, id)).sum();
                return wide + gap(count) + pad.across();
            }
            column::stacked(view, on, (node, id), (width - pad.across()).max(0.0)) + pad.down()
        };
        S::scroll(view, on, scroll, long, |view, on, whole| {
            view.given.holds.from = whole.min;
            let inner = whole.inset(pad);
            if how.way == Axis::Down {
                if how.snaps {
                    let stops = column::starts(view, on, (node, id), inner);
                    view.stage.keep(on, stops_id, Some(stops));
                }
                return column::column(view, on, (node, id), inner);
            }
            let (mut left, mut stops) = (inner.min.x, Vec::new());
            for (child, id) in view.children(node, id) {
                let width = view.wide(on, child, id);
                stops.push(left - inner.min.x);
                let place =
                    Rect::sized(Pos::new(left, inner.min.y), Size::new(width, inner.height()));
                view.draw(on, child, id, place);
                left += width + rest[0];
            }
            if how.snaps {
                view.stage.keep(on, stops_id, Some(stops));
            }
        });
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Scroll, parts.read()))
    }
}
