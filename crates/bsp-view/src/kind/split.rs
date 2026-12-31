//! Two parts with a handle between them, side by side or one above the other. The user's share stays
//! for as long as the app runs, and follows the size of the window. Where two that stand side by
//! side would be narrower than their least, they stand below each other.

use backspin_contract::view::{Kind, Look, Node};

use super::{Here, Nature, Widget, column};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look::{self, APP_PART, LEAST_BLOCK};
use crate::plain::Parts;
use crate::stage::{Slide, Stage};
use crate::view::{View, children};

/// The least width of a part, and its least height where one is above the other.
const LEAST: f32 = 200.0;
const LEAST_HIGH: f32 = 80.0;
/// The handle's room, and the space at either side of it.
const HANDLE: f32 = 8.0;
const BESIDE: f32 = look::SMALL;
const BETWEEN: f32 = HANDLE + 2.0 * BESIDE;

pub(crate) struct Split {
    pub share: f32,
    pub is_down: bool,
    /// Zero for one that names none.
    pub least: [f32; 2],
}

impl Split {
    /// The least of the first part and the most, along the way they stand in; `None` where `room` is
    /// too small for both.
    fn ends(&self, room: f32) -> Option<(f32, f32)> {
        let usual = if self.is_down { LEAST_HIGH } else { LEAST };
        let [first, second] = self.least.map(|own| if own > 0.0 { own } else { usual });
        let most = room - BETWEEN - second;
        (first <= most).then_some((first, most))
    }

    /// How much of `room` the first part takes; `None` where they stand below each other as they
    /// are.
    fn first<'d, S: Stage<'d>>(
        &self,
        view: &View<'d, S>,
        on: &S::Floor,
        (id, room): (Id, f32),
    ) -> Option<f32> {
        let (least, most) = self.ends(room)?;
        let share = view.stage.recall::<f32>(on, share_id(id)).unwrap_or(self.share);
        Some(((room - BETWEEN) * share).clamp(least, most).round())
    }
}

/// Where the user's share is kept.
fn share_id(id: Id) -> Id {
    id.with("share")
}

fn two(node: &Node, id: Id) -> Option<[(&Node, Id); 2]> {
    let mut all = children(node, id);
    Some([all.next()?, all.next()?])
}

impl Widget for Split {
    fn nature(&self, _: &Node) -> Nature {
        Nature::BLOCK
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        _: &mut View<'d, S>,
        _: &S::Floor,
        _: (&'d Node, Id),
        _: bool,
    ) -> f32 {
        2.0 * APP_PART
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
        let both = two(node, id).filter(|_| !self.is_down);
        let (Some([one, two]), Some(first)) = (both, self.first(view, on, (id, width))) else {
            let between = if self.is_down { BETWEEN } else { 0.0 };
            return column::stacked(view, on, (node, id), width) + between;
        };
        let left = view.in_room(first, |view| view.high(on, one.0, one.1, first));
        let rest = width - BETWEEN - first;
        left.max(view.in_room(rest, |view| view.high(on, two.0, two.1, rest)))
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let Here { node, id, rect, .. } = here;
        let room = if self.is_down { rect.height() } else { rect.width() };
        let first = self.ends(room).zip(self.first(view, on, (id, room)));
        let (Some([one, two]), Some(((least, most), first))) = (two(node, id), first) else {
            return column::column(view, on, (node, id), rect);
        };
        // The place of what begins so far along the way they stand in, and is so long there.
        let along = |from: f32, long: f32| {
            let min = rect.min;
            if self.is_down {
                Rect::sized(Pos::new(min.x, min.y + from), Size::new(rect.width(), long))
            } else {
                Rect::sized(Pos::new(min.x + from, min.y), Size::new(long, rect.height()))
            }
        };
        let slide = Slide {
            rect: along(first + BESIDE, HANDLE),
            is_down: self.is_down,
            first,
            least,
            most,
            usual: ((room - BETWEEN) * self.share).clamp(least, most),
        };
        let moved = view.stage.slide(on, id, slide);
        if (moved - first).abs() > f32::EPSILON {
            view.stage.keep(on, share_id(id), Some(moved / (room - BETWEEN)));
        }
        let rest = first + BETWEEN;
        for ((node, id), rect) in [(one, along(0.0, first)), (two, along(rest, room - rest))] {
            // What has no room in its part does not run into the other.
            S::cut(view, on, rect, |view, on| {
                view.in_room(rect.width(), |view| view.draw(on, node, id, rect));
            });
        }
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        let Self { share, is_down, least } = *self;
        Some((Kind::Split { share, is_down, least }, parts.read()))
    }
}
