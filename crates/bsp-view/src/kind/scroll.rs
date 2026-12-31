//! Children below each other that scroll when they are higher than the room, beside the gutter of
//! the bar; or beside each other, across. What is as wide as a share there has that share of what is
//! seen: two of them make a room that is twice as long.

use backspin_contract::view::{Axis, Kind, Look, Node};

use super::{Gives, Here, Nature, Widget, column, least_of_widest, nature, widest};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look::LEAST_BLOCK;
use crate::plain::Parts;
use crate::stage::{Scrolled, Stage};
use crate::view::{Long, View, gaps};

pub(crate) struct Scroll;

fn is_across<'d, S: Stage<'d>>(view: &mut View<'d, S>, node: &'d Node) -> bool {
    let how = view.room(node).and_then(|own| own.scrolls);
    how.is_some_and(|own| own.way == Axis::Across)
}

/// How wide a child of one that scrolls across is where `room` of it is seen.
fn child_wide<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&'d Node, Id),
    room: f32,
) -> f32 {
    let own = view.own(node);
    match own.width {
        Some(long @ Long::Share(_)) if room.is_finite() => own.clamped(long.of(room)),
        _ => view.wide(on, node, id),
    }
}

/// How wide the children of one that scrolls across are beside each other.
fn whole<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    (node, id): (&'d Node, Id),
    room: f32,
) -> f32 {
    let gap = view.own(node).gap[0];
    let all = view.children(node, id);
    let gaps = gaps(all.len(), gap);
    all.into_iter().map(|at| child_wide(view, on, at, room)).sum::<f32>() + gaps
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "what it means for a page that something scrolls"
)]
impl<'d, S: Stage<'d>> View<'d, S> {
    /// Whether all of `node` that fills a room ([`Self::gives_way`]) scrolls at the end of it. What
    /// scrolls goes on below the edge of a window; a button that ends a page would stick to it.
    pub fn runs_out(&mut self, on: &S::Floor, node: &'d Node) -> bool {
        match nature(node).gives {
            Gives::Way | Gives::AsItIs => true,
            Gives::Size => false,
            Gives::WithParts => {
                let mut parts = node.children.iter().filter(|own| !own.kind.is_nothing());
                if is_down(node) {
                    let last = parts.next_back();
                    last.is_some_and(|own| self.gives_way(on, own) && self.runs_out(on, own))
                } else {
                    parts.all(|own| !self.gives_way(on, own) || self.runs_out(on, own))
                }
            }
        }
    }
}

/// Whether the children of `node` stand below each other.
fn is_down(node: &Node) -> bool {
    !matches!(
        node.kind,
        Kind::Row
            | Kind::Wrap
            | Kind::Stack
            | Kind::Grid { .. }
            | Kind::Table
            | Kind::Columns { .. }
            | Kind::Split { is_down: false, .. }
    )
}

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
        if is_across(view, at.0) {
            whole(view, on, at, f32::INFINITY)
        } else {
            widest(view, on, at)
        }
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
    ) -> f32 {
        // What scrolls across needs no more room than anything else.
        let least = least_of_widest(view, on, at);
        if is_across(view, at.0) { least.min(LEAST_BLOCK) } else { least }
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        width: f32,
    ) -> f32 {
        if !is_across(view, at.0) {
            return column::stacked(view, on, at, width);
        }
        let all = view.children(at.0, at.1).into_iter();
        let high = |(node, id): (&'d Node, Id)| {
            let wide = child_wide(view, on, (node, id), width);
            view.high(on, node, id, wide)
        };
        all.map(high).fold(0.0, f32::max)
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
                return whole(view, on, (node, id), rect.width()) + pad.across();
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
                let width = child_wide(view, on, (child, id), rect.width());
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
