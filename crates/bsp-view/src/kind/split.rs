//! Two parts side by side with a handle between them. The user's share stays for as long as the app
//! runs, and follows the window's width. Where both parts would be narrower than [`LEAST`], they
//! stand below each other.

use backspin_contract::view::{Kind, Look, Node};

use super::{Here, Nature, Widget, column};
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look::{self, APP_PART, LEAST_BLOCK};
use crate::plain::Parts;
use crate::stage::{Slide, Stage};
use crate::view::{View, children};

/// The narrowest part.
const LEAST: f32 = 200.0;
/// The handle's room, and the space at either side of it.
const HANDLE: f32 = 8.0;
const BESIDE: f32 = look::SMALL;
const BETWEEN: f32 = HANDLE + 2.0 * BESIDE;

pub(crate) struct Split {
    pub share: f32,
}

impl Split {
    /// The width of the first part in `room`; `None` where they stand below each other.
    fn first<'d, S: Stage<'d>>(
        &self,
        view: &View<'d, S>,
        on: &S::Floor,
        (id, room): (Id, f32),
    ) -> Option<f32> {
        let room = room - BETWEEN;
        if room < 2.0 * LEAST {
            return None;
        }
        let share = view.stage.recall::<f32>(on, share_id(id)).unwrap_or(self.share);
        Some((room * share).clamp(LEAST, room - LEAST).round())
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
        let first = self.first(view, on, (id, width));
        let (Some([one, two]), Some(first)) = (two(node, id), first) else {
            return column::stacked(view, on, (node, id), width);
        };
        let left = view.high(on, one.0, one.1, first);
        left.max(view.high(on, two.0, two.1, width - BETWEEN - first))
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let Here { node, id, rect, .. } = here;
        let first = self.first(view, on, (id, rect.width()));
        let (Some([one, two]), Some(width)) = (two(node, id), first) else {
            return column::column(view, on, (node, id), rect);
        };
        let room = rect.width() - BETWEEN;
        let handle = Pos::new(rect.min.x + width + BESIDE, rect.min.y);
        let slide = Slide {
            rect: Rect::sized(handle, Size::new(HANDLE, rect.height())),
            width,
            least: LEAST,
            most: room - LEAST,
            usual: (room * self.share).clamp(LEAST, room - LEAST),
        };
        let moved = view.stage.slide(on, id, slide);
        if (moved - width).abs() > f32::EPSILON {
            view.stage.keep(on, share_id(id), Some(moved / room));
        }
        let left = Rect::sized(rect.min, Size::new(width, rect.height()));
        let right = rect.with_left(rect.min.x + width + BETWEEN);
        for ((node, id), rect) in [(one, left), (two, right)] {
            // What has no room in its part does not run into the other.
            S::cut(view, on, rect, |view, on| view.draw(on, node, id, rect));
        }
    }

    fn plain(&self, _: &mut Look, parts: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        Some((Kind::Split { share: self.share }, parts.read()))
    }
}
