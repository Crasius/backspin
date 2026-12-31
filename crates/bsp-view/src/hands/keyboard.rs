//! Whom the keyboard reaches, where Tab stops in a walk, and what the keys do.
//!
//! **Enter and Space** click what has the keyboard, unless it has a hand of its own for the key.
//! That is found here and not by the painter, so it holds for whatever has a hand, a part of a
//! drawing too, wherever the pointer is. A key is heard once: one of the app's own controls has
//! answered by the time the view is drawn, and what is around it does not hear the key again.

use backspin_contract::link::Cause;
use backspin_contract::view::{
    Behaviour, Button, Gesture, Keys, Node, Phase, Value, Walk, answering,
};

use super::under::Place;
use super::{Act, Did, turns};
use crate::alive::Entry;
use crate::geometry::Rect;
use crate::id::Id;
use crate::stage::{Arrows, Stage};
use crate::view::View;

/// The keys that do what a click does.
const PRESSES: [&str; 2] = ["Enter", "Space"];

#[expect(clippy::multiple_inherent_impl, reason = "what the hands do stands in files of its own")]
impl<'d, S: Stage<'d>> View<'d, S> {
    /// A control of the painter's own has the keyboard as `own`: it says so for each it draws, so
    /// that the keyboard finds into what opens and along a walk. Whether Tab stops there.
    pub fn keyed(&mut self, node: &Node, own: Id) -> bool {
        self.alive.find(node).is_none_or(|at| !self.can_be_used(at) || self.stops(at, own))
    }

    /// Notes that the keyboard can go to the entry `at`, which its painter knows as `id`; whether
    /// Tab stops there. In a walk it stops at one of all, and the arrows go to the others.
    pub(crate) fn stops(&mut self, at: usize, id: Id) -> bool {
        self.under.stops.push((at, id));
        let own = self.alive.entry(at).map(|own| own.id);
        match self.walk_of(at) {
            Some((_, walk, _)) => {
                let kept = self.alive.kept();
                let stop = kept.nodes.get(&walk).and_then(|own| own.walk_stop);
                stop.is_none() || stop == own
            }
            None => true,
        }
    }

    /// The walk the entry `at` stands in.
    pub(super) fn walk_of(&self, at: usize) -> Option<(usize, Id, Walk)> {
        let around = self.alive.entry(at)?.around;
        self.alive.chain(around).find_map(|(at, own)| match own.what.look().does.as_deref() {
            Some(Behaviour::Walk { way }) => Some((at, own.id, *way)),
            _ => None,
        })
    }

    /// The keys of what has the keyboard, from the innermost outwards; while nothing in the view has it, those
    /// of its outermost node, where the view is a page ([`Stage::page_hears`]). Whether one did something.
    pub(super) fn typed(&mut self, on: &S::Floor) -> bool {
        let is_page = self.under.focus.is_none() && self.stage.is_page();
        let page = self.alive.root().filter(|_| is_page);
        let chain: Vec<_> = self.alive.chain(self.under.focus.or(page)).collect();
        let mut has_typed = false;
        for (at, own) in chain {
            if !self.can_be_used(at) {
                continue;
            }
            let is_it = self.under.focus == Some(at);
            if is_it && own.what.is_control() {
                has_typed |= self.presses(on).is_some();
            }
            let look = own.what.look();
            for hand in &look.hands {
                let Gesture::Key(key) = &hand.what else { continue };
                if is_page && !self.stage.page_hears(on, key) {
                    continue;
                }
                let same = |own: &Gesture| *own == hand.what;
                let takes = |keys: Keys| {
                    let own = answering(&look.hands, same, keys).and_then(|at| look.hands.get(at));
                    own.is_some_and(|own| std::ptr::eq(own, hand))
                };
                self.stage.keeps(on, key, &takes);
                let Some(keys) = self.stage.key(on, key, &takes) else { continue };
                has_typed = true;
                let said = self.does(&hand.does);
                if let Some(action) = hand.action {
                    let at = self.under.places.get(&at).map_or_default(Place::middle);
                    let (did, button) = (Did::Click, Button::Left);
                    let act = Act { who: own.id, did, at, from: at, button, keys };
                    let hand = Value::Hand(self.hand_at(&act, Phase::Whole, 0));
                    self.stage.send(action, said.unwrap_or(hand), Cause::User);
                }
            }
            if is_it
                && Self::is_pressed(own.what)
                && let Some(keys) = self.presses(on)
            {
                self.click_on(on, at, keys);
                has_typed = true;
            }
            if !is_page {
                has_typed |= self.arrows(on, (at, own));
            }
        }
        has_typed
    }

    /// Takes the keys that press what has the keyboard, with what is held.
    fn presses(&mut self, on: &S::Floor) -> Option<Keys> {
        PRESSES.into_iter().filter_map(|key| self.stage.key(on, key, &|_| true)).last()
    }

    /// The arrows that do something in the view while `node`, a control of the painter's own, has the keyboard:
    /// those of a walk it stands in.
    pub fn arrows_at(&self, node: &Node) -> Arrows {
        self.alive.find(node).map_or_default(|at| self.arrows_of(at))
    }

    /// The same for the entry `at` ([`Self::arrows`]).
    pub(super) fn arrows_of(&self, at: usize) -> Arrows {
        let mut taken = Arrows::default();
        let usable = self.alive.chain(Some(at)).filter(|(at, _)| self.can_be_used(*at));
        for (_, own) in usable {
            let look = own.what.look();
            let (across, down) = match look.does.as_deref() {
                Some(Behaviour::Range(_) | Behaviour::Point(_)) => (true, true),
                Some(Behaviour::Walk { way }) => {
                    (turns::walks(*way, "ArrowLeft"), turns::walks(*way, "ArrowUp"))
                }
                _ => (false, false),
            };
            taken.across |= across || (!look.group.is_empty() && self.has_stops_over(&look.group));
            taken.down |= down;
        }
        taken
    }

    /// The arrows on what is turned, walked, or has a pointer of its own.
    fn arrows(&mut self, on: &S::Floor, (at, own): (usize, Entry<'d>)) -> bool {
        let look = own.what.look();
        let any = |_: Keys| true;
        let mut has_gone = false;
        if let Some(does @ (Behaviour::Range(_) | Behaviour::Point(_))) = look.does.as_deref() {
            for key in turns::KEYS {
                let Some(keys) = self.stage.key(on, key, &any) else { continue };
                let Some(before) = self.turned_to(on, at) else { continue };
                if let Some(to) = turns::by_key(does, before, key, keys.shift) {
                    self.turned(on, at, (before, to), true);
                    has_gone = true;
                }
            }
        }
        if let Some(Behaviour::Walk { way }) = look.does.as_deref() {
            for key in ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"] {
                if !turns::walks(*way, key) || self.stage.key(on, key, &any).is_none() {
                    continue;
                }
                if let Some((next, id)) = self.next_in(at, *way, key) {
                    self.stage.focus_on(on, id);
                    // Tab stops there from now on: a painter takes the keyboard from what is no stop.
                    self.under.focus = Some(next);
                }
                has_gone = true;
            }
        }
        let has_stops = !look.group.is_empty() && self.has_stops_over(&look.group);
        if has_stops {
            for (key, by) in [("ArrowLeft", -1), ("ArrowRight", 1)] {
                if self.stage.key(on, key, &any).is_some() {
                    let mut kept = self.alive.kept();
                    if kept.lives.step(&look.group, by) {
                        kept.left_at = self.under.pointer;
                        has_gone = true;
                    }
                }
            }
        }
        has_gone
    }

    /// Whether a value follows the pointer over `group` from one place to the next.
    pub(crate) fn has_stops_over(&self, group: &str) -> bool {
        self.alive.kept().lives.stop(group, self.alive.world.now).is_some()
    }

    /// Who of the walk `walk` is next to who has the keyboard.
    fn next_in(&self, walk: usize, way: Walk, key: &str) -> Option<(usize, Id)> {
        let is_in = |at: usize| self.walk_of(at).is_some_and(|(own, ..)| own == walk);
        let stops = self.under.stops.iter().filter(|(at, _)| is_in(*at));
        let all: Vec<(Rect, usize, Id)> = stops
            .filter_map(|(at, id)| Some((self.under.places.get(at)?.rect, *at, *id)))
            .collect();
        let rects: Vec<Rect> = all.iter().map(|(rect, ..)| *rect).collect();
        let now = all.iter().position(|(_, at, _)| Some(*at) == self.under.focus)?;
        let next = turns::next(&rects, now, way, key)?;
        all.get(next).map(|(_, at, id)| (*at, *id))
    }

    /// Where Tab stops in each walk: at who has the keyboard, else at the one that is on, else at
    /// the first.
    pub(super) fn walks(&mut self) {
        let mut found: Vec<(usize, Id, u8)> = Vec::new();
        for (at, _) in &self.under.stops {
            let (Some((walk, ..)), Some(own)) = (self.walk_of(*at), self.alive.entry(*at)) else {
                continue;
            };
            let is_on =
                matches!(own.what.look().does.as_deref(), Some(Behaviour::Pick { is_on: true }));
            let weight = if self.under.focus == Some(*at) { 2 } else { u8::from(is_on) };
            match found.iter_mut().find(|(own, ..)| *own == walk) {
                Some(best) if best.2 >= weight => {}
                Some(best) => (best.1, best.2) = (own.id, weight),
                None => found.push((walk, own.id, weight)),
            }
        }
        for (walk, stop, _) in found {
            self.alive.note(walk, |own| own.walk_stop = Some(stop));
        }
    }
}
