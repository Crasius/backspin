//! What opens over a node ([`Above`]): where it stands, when it is there, and what closes it.
//!
//! One with a flag is there while the flag is on: the keyboard goes in, and Escape or a press beside
//! it puts the flag off and gives the keyboard back. One without is a tip: it comes when the pointer
//! has rested on the node, or the keyboard is on it, and takes no click.

use backspin_contract::view::{Above, Align, Effect, Side, State};

use crate::alive::ABOVE;
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::look;
use crate::stage::Stage;
use crate::view::{View, root_id};

/// So long the pointer rests before a tip comes, in seconds.
const RESTS: f64 = 0.35;
/// Between a node and what opens over it, and between that and the edge of the window.
const BESIDE: f32 = look::TINY;
const INSIDE: f32 = look::SMALL;
/// As wide as one is that names no width.
const WIDEST: f32 = 360.0;
/// Around what stands on the app's own surface.
const PAD: f32 = look::SMALL;

/// Something that stands over the view, for its painter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Floating {
    pub id: Id,
    /// All of it, its surface too.
    pub rect: Rect,
    /// What it belongs to: a press there is the node's to answer and closes nothing.
    pub anchor: Rect,
    /// Without the app's surface under it.
    pub is_bare: bool,
    /// The hand reaches it, and it closes ([`Stage::closes`]). A tip does neither.
    pub takes_hands: bool,
}

impl<'d, S: Stage<'d>> View<'d, S> {
    /// Draws what opens over the entry `at`, which stands in `rect`, while it is open.
    pub(crate) fn above(&mut self, on: &mut S::Floor, at: usize, rect: Rect) {
        let Some(entry) = self.alive.entry(at) else { return };
        let Some(above) = entry.what.look().above.as_deref() else { return };
        let is_tip = above.flag.is_empty();
        let is_open = if is_tip { self.rests_on(at) } else { self.is(at, State::Open) };
        let was_open = self.alive.kept().nodes.get(&entry.id).is_some_and(|own| own.was_open);
        self.alive.note(at, |own| own.was_open = is_open);
        if !is_open {
            return;
        }
        let (anchor, place_id) = (self.seen_at(rect), entry.id.with(ABOVE));
        let id = root_id(place_id, &above.node);
        // It stands over the view, and nothing that is done to what is around the node is done to it.
        let given = self.given;
        let groups = std::mem::take(&mut self.groups);
        (self.given.ink, self.given.set) = Default::default();
        let window = self.stage.window(on);
        let pad = if above.is_bare { 0.0 } else { PAD };
        let widest = (window.width() - 2.0 * INSIDE).max(1.0);
        self.given.width = widest;
        let wide = self.wide(on, &above.node, id).min(WIDEST.max(self.said_width(&above.node)));
        let width = (wide + 2.0 * pad).min(widest);
        self.given.width = width - 2.0 * pad;
        let high = self.high(on, &above.node, id, width - 2.0 * pad) + 2.0 * pad;
        let size = Size::new(width, high.min(window.height() - 2.0 * INSIDE));
        let place = placed(above, anchor, size, window);
        let takes_hands = !is_tip;
        let is_bare = above.is_bare;
        let floating = Floating { id: place_id, rect: place, anchor, is_bare, takes_hands };
        let before = self.under.stops();
        S::above(self, on, floating, |view, on| {
            view.draw(on, &above.node, id, place.shrink(pad));
        });
        if takes_hands && self.stage.closes(on, floating) {
            self.does(&[Effect::Set(above.flag.clone(), 0.0)]);
            let opener = self.under.stop_of(at).unwrap_or_else(|| entry.id.with("surface"));
            self.stage.focus_on(on, opener);
            self.alive.is_moving = true;
        } else if takes_hands && !was_open {
            // The keyboard goes to the first thing in it.
            if let Some(first) = self.under.stop(before) {
                self.stage.focus_on(on, first);
            }
        }
        (self.given, self.groups) = (given, groups);
    }

    /// Whether the pointer has rested on the entry, or the keyboard is on it. A hand's own: a tool
    /// that puts all of a view under one opens no tips.
    fn rests_on(&mut self, at: usize) -> bool {
        if self.alive.is_by_hand(at, State::FocusSeen) {
            return true;
        }
        let now = self.alive.world.now;
        let by_hand = |state| self.alive.is_by_hand(at, state);
        let is_over = by_hand(State::Hover) && !by_hand(State::Pressed);
        let mut since = now;
        self.alive.note(at, |own| {
            own.rests_since = is_over.then(|| own.rests_since.unwrap_or(now));
            since = own.rests_since.unwrap_or(now);
        });
        let left = RESTS - (now - since);
        if is_over && left > 0.0 {
            self.due = Some(self.due.map_or(left, |own| own.min(left)));
        }
        is_over && left <= 0.0
    }
}

/// Where something of `size` stands beside `anchor`: on the side it names if there is room, else on
/// the other one, and inside `window`.
fn placed(above: &Above, anchor: Rect, size: Size, window: Rect) -> Rect {
    let room = window.shrink(INSIDE);
    let part = look::before(above.align);
    // Centred over a node, unless it names an edge.
    let part = if above.align == Align::Auto { 0.0 } else { part };
    let along = |from: f32, long: f32, own: f32| (long - own).mul_add(part, from);
    let over = anchor.min.y - BESIDE - size.y;
    let below = anchor.max.y + BESIDE;
    let left = anchor.min.x - BESIDE - size.x;
    let right = anchor.max.x + BESIDE;
    let (fits_over, fits_below) = (over >= room.min.y, below + size.y <= room.max.y);
    let (fits_left, fits_right) = (left >= room.min.x, right + size.x <= room.max.x);
    let across = along(anchor.min.x, anchor.width(), size.x);
    let down = along(anchor.min.y, anchor.height(), size.y);
    let at = match above.side {
        Side::Below if fits_below || !fits_over => Pos::new(across, below),
        Side::Over if !fits_over && fits_below => Pos::new(across, below),
        Side::Below | Side::Over => Pos::new(across, over),
        Side::Right if fits_right || !fits_left => Pos::new(right, down),
        Side::Left if !fits_left && fits_right => Pos::new(right, down),
        Side::Left | Side::Right => Pos::new(left, down),
    };
    let inside = |at: f32, from: f32, to: f32, own: f32| at.min(to - own).max(from);
    let x = inside(at.x, room.min.x, room.max.x, size.x);
    Rect::sized(Pos::new(x, inside(at.y, room.min.y, room.max.y, size.y)), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_opens_on_the_side_it_names_where_there_is_room_and_stays_in_the_window() {
        let window = Rect::sized(Pos::new(0.0, 0.0), Size::new(1000.0, 600.0));
        let anchor = |x: f32, y: f32| Rect::sized(Pos::new(x, y), Size::new(100.0, 30.0));
        let own = |side, align| Above { side, align, ..Above::default() };
        let size = Size::new(200.0, 100.0);
        let cases = [
            (own(Side::Below, Align::Auto), anchor(400.0, 200.0), (400.0, 234.0)),
            (own(Side::Below, Align::Center), anchor(400.0, 200.0), (350.0, 234.0)),
            (own(Side::Below, Align::End), anchor(400.0, 550.0), (300.0, 446.0)),
            (own(Side::Over, Align::Auto), anchor(400.0, 200.0), (400.0, 96.0)),
            (own(Side::Over, Align::Auto), anchor(400.0, 50.0), (400.0, 84.0)),
            (own(Side::Right, Align::Auto), anchor(400.0, 200.0), (504.0, 200.0)),
            (own(Side::Right, Align::Center), anchor(850.0, 200.0), (646.0, 165.0)),
            (own(Side::Left, Align::Auto), anchor(100.0, 550.0), (204.0, 492.0)),
            (own(Side::Below, Align::Auto), anchor(950.0, 200.0), (792.0, 234.0)),
        ];
        for (above, anchor, (x, y)) in cases {
            let at = placed(&above, anchor, size, window).min;
            assert_eq!(
                at,
                Pos::new(x, y),
                "{:?} {:?} at {:?}",
                above.side,
                above.align,
                anchor.min
            );
        }
    }
}
