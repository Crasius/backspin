//! Who stands under the hands ([`Under`]), and in which states that puts them.
//!
//! While a frame is drawn each node that something can happen to says where it stands
//! ([`View::reached`]); what is drawn later lies on top.

use backspin_contract::view::{Behaviour, Button, Gesture, Hand, Node, On, State};

use super::{Event, Taker, turns};
use crate::alive::{Entry, turned};
use crate::geometry::{Pos, Rect};
use crate::id::Id;
use crate::paint::surface::{Frame, Group};
use crate::stage::{Is, Reach, Stage};
use crate::view::{ByNode, View};

/// Where something stands, for the places a hand says.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    /// The node, or the box around the outline of a part.
    pub rect: Rect,
    /// The units a part is drawn in.
    pub frame: Option<Frame>,
    /// What is done to what stands around it, from the outermost.
    groups: Vec<Group>,
}

impl Place {
    /// A point of the window in its own points or units, and in shares of it.
    pub fn of(&self, at: Pos) -> ([f32; 2], [f32; 2]) {
        let at = self.groups.iter().fold(at, |at, own| own.back(at));
        let Rect { min, .. } = self.rect;
        let part =
            |from: f32, own: f32, long: f32| if long > 0.0 { (own - from) / long } else { 0.0 };
        let part = [part(min.x, at.x, self.rect.width()), part(min.y, at.y, self.rect.height())];
        let own = self.frame.map_or([at.x - min.x, at.y - min.y], |frame| frame.back(at));
        (own, part)
    }

    /// This far across it, in shares, in the middle of its height, where it is seen.
    pub(super) fn at(&self, across: f32) -> Pos {
        let at = Pos::new(self.rect.width().mul_add(across, self.rect.min.x), self.rect.center().y);
        self.groups.iter().rev().fold(at, |at, own| own.at(at))
    }

    /// The middle of it, where it is seen.
    pub(super) fn middle(&self) -> Pos {
        self.groups.iter().rev().fold(self.rect.center(), |at, own| own.at(at))
    }
}

/// Who stands under the hand in this frame.
#[derive(Debug, Default)]
pub(crate) struct Under {
    pub(super) events: Vec<Event>,
    pub(super) pointer: Option<Pos>,
    /// Who lies on top at the place of each event, and at last at the pointer's; and whether a click
    /// there is a link's in its words.
    pub(super) tops: Vec<(Option<usize>, bool)>,
    pub places: ByNode<usize, Place>,
    /// All the pointer is on, from the bottom up.
    pub(super) over: Vec<usize>,
    /// Those the keyboard reaches, in the order they are drawn, with the id the painter knows them
    /// by.
    pub(super) stops: Vec<(usize, Id)>,
    pub(super) focus: Option<usize>,
}

impl Under {
    /// How many the keyboard reaches so far, and one of them by its number.
    pub fn stops(&self) -> usize {
        self.stops.len()
    }

    pub fn stop(&self, at: usize) -> Option<Id> {
        self.stops.get(at).map(|(_, id)| *id)
    }

    /// What the keyboard knows the entry `at` by.
    pub fn stop_of(&self, at: usize) -> Option<Id> {
        self.stops.iter().find(|(own, _)| *own == at).map(|(_, id)| *id)
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "what the hands do stands in files of its own")]
impl<'d, S: Stage<'d>> View<'d, S> {
    /// Before the frame is drawn: what the hands did since the last one.
    pub(crate) fn listen(&mut self, on: &S::Floor) {
        let events = self.stage.events(on);
        let pointer = self.stage.pointer(on);
        let tops = vec![(None, false); events.len() + 1];
        self.under = Under { events, pointer, tops, ..Under::default() };
    }

    /// Notes that the entry `at` stands in `rect`, over all that was drawn before it; `holds` says
    /// whether a point of `rect` is on it. Whether the pointer is.
    pub(crate) fn reached(
        &mut self,
        on: &S::Floor,
        at: usize,
        (rect, frame): (Rect, Option<Frame>),
        holds: impl Fn(Pos) -> bool,
    ) -> bool {
        let is_on = self.found(on, rect, holds);
        for (top, is_on) in self.under.tops.iter_mut().zip(&is_on) {
            if *is_on {
                *top = (Some(at), false);
            }
        }
        let groups = self.groups.clone();
        self.under.places.insert(at, Place { rect, frame, groups });
        let is_over = is_on.last().copied().unwrap_or_default();
        if is_over {
            self.under.over.push(at);
        }
        is_over
    }

    /// Whether the place of each event lies in `rect`, and at last the pointer.
    fn found(&self, on: &S::Floor, rect: Rect, holds: impl Fn(Pos) -> bool) -> Vec<bool> {
        let seen = self.seen_at(rect).cut(self.stage.seen(on));
        let places = self.under.events.iter().map(|own| own.at()).chain([self.under.pointer]);
        let is_on =
            |own: Pos| seen.holds(own) && holds(self.under(own)) && self.stage.is_free(on, own);
        places.map(|own| own.is_some_and(is_on)).collect()
    }

    /// A link in the words of the node being drawn stands in `rect`: a click there is its own.
    pub(crate) fn linked(&mut self, on: &S::Floor, rect: Rect) {
        if self.under.tops.is_empty() {
            return;
        }
        let is_on = self.found(on, rect, |_| true);
        for ((_, is_kept), is_on) in self.under.tops.iter_mut().zip(is_on) {
            *is_kept |= is_on;
        }
    }

    /// Notes what the pointer and the keyboard do to the entry `at`, before it is painted; `own` is
    /// the id its painter knows it by where it has the keyboard itself.
    pub(crate) fn feel(&mut self, on: &S::Floor, at: usize, own: Option<Id>, is_over: bool) {
        let Some(Entry { id, what, .. }) = self.alive.entry(at) else { return };
        let can_be_used = self.can_be_used(at);
        let focus = self.stage.focus(on);
        let place = self.under.places.get(&at).map(|own| self.seen_at(own.rect));
        let is_within =
            focus.is_some_and(|(focus, _)| place.is_some_and(|place| place.holds(focus.center())));
        let is_focus =
            own.map_or(is_within && what.is_control(), |own| self.stage.has_focus(on, own));
        let is_seen = focus.is_some_and(|(_, is_seen)| is_seen);
        if is_focus || (is_within && what.is_control()) {
            self.under.focus = Some(at);
        }
        let mut kept = self.alive.kept();
        // While the hand holds something, nothing else is under it.
        let is_ours = kept.hands.holds().is_none_or(|who| who.contains(&id));
        let is_dragged = kept.hands.dragged() == Some(id);
        let is_pressed = kept.hands.presses(id) && is_over;
        let turns = turned(what.look()).is_some();
        let is_carried = self.carries(what.look());
        let memory = kept.nodes.entry(id).or_default();
        for (state, is_so) in [
            (State::Hover, can_be_used && is_ours && (is_over || is_dragged)),
            (State::Pressed, can_be_used && (is_pressed || (is_dragged && turns))),
            (State::Dragged, is_carried || (is_dragged && !turns)),
            (State::Focus, is_focus),
            (State::FocusSeen, is_focus && is_seen),
            (State::FocusWithin, is_focus || is_within),
        ] {
            memory.states.put(state, is_so);
        }
    }

    /// A state only the painter knows of a node, for a look that waits for it: that nothing is typed in
    /// a field of its own, or that the add-on does not know what is.
    pub fn is_in(&mut self, node: &Node, state: State, is_so: bool) {
        if let Some(at) = self.alive.find(node) {
            self.alive.tell(at, state, is_so);
        }
    }

    /// Whether neither the entry nor anything around it says why it cannot be used.
    pub(crate) fn can_be_used(&self, at: usize) -> bool {
        !self.alive.is_disabled(at)
    }

    /// How the entry `at` answers beyond what every node can.
    pub(crate) fn reach(&mut self, on: &S::Floor, at: usize, mut own: Reach<'d>) -> Reach<'d> {
        let Some(entry) = self.alive.entry(at) else { return own };
        let look = entry.what.look();
        let is_pressed = |hand: &Hand| hand.what == Gesture::Click(Button::Left);
        let is_clicked = look.hands.iter().any(is_pressed)
            || entry.what.action(On::Click).is_some()
            || look.shows.is_some();
        let has_keys = look.hands.iter().any(|own| matches!(own.what, Gesture::Key(_)));
        let mut has_keyboard = own.is_clickable || is_clicked || has_keys;
        own.is_clickable |= is_clicked;
        match look.does.as_deref() {
            Some(Behaviour::Press) => (own.is, own.is_clickable) = (Is::Button, true),
            Some(Behaviour::Toggle { is_on }) => {
                let is_on = self.shown(on, entry.id, is_on);
                (own.is, own.is_clickable) = (Is::Switch(is_on), true);
            }
            Some(Behaviour::Pick { is_on }) => {
                (own.is, own.is_clickable) = (Is::Choice(*is_on), true);
            }
            Some(Behaviour::Range(range)) => {
                let at = self.turned_to(on, at).map_or(range.at, |own| own[0]);
                let digits = turns::digits(range);
                let words = format!("{}{}", self.stage.number(at, digits), range.unit);
                let (least, most, step) = (range.least, range.most, range.step);
                (own.is, has_keyboard) = (Is::Number { at, least, most, step, words }, true);
            }
            Some(Behaviour::Point(_)) => has_keyboard = true,
            Some(Behaviour::Walk { .. }) | None => {
                if !own.is_clickable {
                    own.is = Is::Words;
                }
                has_keyboard |= !look.group.is_empty() && self.has_stops_over(&look.group);
            }
        }
        has_keyboard |= own.is_clickable;
        own.is_stop = has_keyboard && self.can_be_used(at) && self.stops(at, own.id);
        own.takes_wheel = self.alive.kept().wheel == Some(entry.id);
        own.takes_arrows = self.walk_of(at).is_some()
            || turned(look).is_some()
            || (!look.group.is_empty() && self.has_stops_over(&look.group));
        own
    }

    pub(super) fn taker(&self, at: usize, own: Entry<'d>) -> Taker<'d> {
        Taker { at, id: own.id, what: own.what, can_be_used: self.can_be_used(at) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Size;

    #[test]
    fn a_place_is_said_in_points_in_units_and_in_shares() {
        let rect = Rect::sized(Pos::new(10.0, 20.0), Size::new(100.0, 50.0));
        let node = Place { rect, frame: None, groups: Vec::new() };
        assert_eq!(node.of(Pos::new(60.0, 30.0)), ([50.0, 10.0], [0.5, 0.2]));
        // Seen twice as large around its middle.
        let group = Group { scale: 2.0, ..Group::of(rect.center()) };
        let grown = Place { groups: vec![group], frame: None, rect };
        assert_eq!(grown.of(Pos::new(110.0, 45.0)), ([75.0, 25.0], [0.75, 0.5]));
        let frame = Frame { rect, size: [10.0, 5.0], across: 10.0, down: 10.0, scale: 10.0 };
        let part = Place { frame: Some(frame), ..node };
        assert_eq!(part.of(Pos::new(60.0, 30.0)).0, [5.0, 1.0]);
    }
}
