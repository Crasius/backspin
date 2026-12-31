//! Tells apart what the user's hand does: a click, a second one, a hold, a drag. It knows no node
//! and no pixel: it is told what happened and whom it could be for ([`Taker`]), and says what was
//! meant and who hears it ([`Act`]).
//!
//! - **One hears it**: the innermost under the pointer that has the gesture. One of the app's own
//!   controls keeps from what is around it all that it answers itself.
//! - **The press decides whom a hand is for.** A drag and a hold stay with who was under the press,
//!   wherever the pointer goes; a click comes when the button is let go over the same one.
//! - **A drag begins** when the pointer is [`MOVED`] points away, and only where one is heard: a
//!   button that is pressed with an unsteady hand is still clicked.
//! - **What is turned** follows from the press on, but for a press on a part of it that hears a click, such
//!   as a mark on a timeline: there it is turned once the pointer moves away.

use backspin_contract::view::{
    Behaviour, Button, Effect, Gesture, Hand, Keys, Look, On, Phase, answering,
};

use crate::alive::What;
use crate::geometry::Pos;
use crate::id::Id;

/// How far the pointer goes, in points, before a press is a drag.
pub(crate) const MOVED: f32 = 4.0;
/// Within so many seconds a second click makes a double one of the first.
pub(crate) const AGAIN: f64 = 0.4;

/// What happened with the pointer since the frame before, in its order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Moved(Pos),
    Pressed(Button, Pos, Keys),
    Released(Button, Pos, Keys),
    /// So many notches to the right and down.
    Turned([f32; 2], Pos, Keys),
    /// Escape, or another window has the pointer now: what was held is let go without meaning it.
    Gone,
}

impl Event {
    pub const fn at(self) -> Option<Pos> {
        match self {
            Self::Moved(at)
            | Self::Pressed(_, at, _)
            | Self::Released(_, at, _)
            | Self::Turned(_, at, _) => Some(at),
            Self::Gone => None,
        }
    }
}

/// Somebody under the pointer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Taker<'d> {
    pub at: usize,
    pub id: Id,
    pub what: What<'d>,
    /// Neither it nor anything around it says why it cannot be used.
    pub can_be_used: bool,
}

/// What was done, by whom it is heard.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Act {
    pub who: Id,
    pub did: Did,
    pub at: Pos,
    pub from: Pos,
    pub button: Button,
    pub keys: Keys,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Did {
    /// A [`Hand`] of it: what it does.
    Hand(Heard, Phase),
    /// The pointer came or went.
    Over(Heard, bool),
    /// So many notches.
    Wheel(Heard, [f32; 2]),
    /// What it does without a hand of its own.
    Click,
    Open,
    /// It is turned ([`Behaviour::Range`], [`Behaviour::Point`]).
    Turn(Phase),
}

/// What a hand of a node does, kept from the start of a drag to its end.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Heard {
    pub action: Option<u32>,
    pub does: Vec<Effect>,
    /// See [`backspin_contract::view::HandAt::grip`].
    pub grip: u32,
    pub has_path: bool,
}

impl Heard {
    fn of(hand: &Hand) -> Self {
        let has_path = matches!(hand.what, Gesture::Drag { has_path: true, .. });
        Self { action: hand.action, does: hand.does.clone(), grip: 0, has_path }
    }
}

/// What the hand may mean.
#[derive(Clone, Copy, Debug)]
enum Want {
    Click(Button),
    Single(Button),
    Double(Button),
    Hold(Button),
    Press(Button),
    Release(Button),
    Drag(Button),
    Wheel,
    Hover,
}

impl Want {
    fn is(self, own: &Gesture) -> bool {
        match (self, own) {
            (Self::Click(asked), Gesture::Click(own))
            | (Self::Single(asked), Gesture::Single(own))
            | (Self::Double(asked), Gesture::Double(own))
            | (Self::Hold(asked), Gesture::Hold { button: own, .. })
            | (Self::Press(asked), Gesture::Press(own))
            | (Self::Release(asked), Gesture::Release(own))
            | (Self::Drag(asked), Gesture::Drag { button: own, .. }) => asked == *own,
            (Self::Wheel, Gesture::Wheel) | (Self::Hover, Gesture::Hover) => true,
            _ => false,
        }
    }
}

/// How one under the pointer takes it.
enum Answer<'d> {
    /// It is not for this one, but maybe for who is around it.
    No,
    /// It keeps it, and the app does what there is to do.
    Keeps,
    Hand(&'d Hand),
    Click,
    Open,
    Turn,
}

fn turns(look: &Look) -> bool {
    matches!(look.does.as_deref(), Some(Behaviour::Range(_) | Behaviour::Point(_)))
}

fn ask<'d>(own: &Taker<'d>, want: Want, keys: Keys) -> Answer<'d> {
    let (look, is_control) = (own.what.look(), own.what.is_control());
    let hand = hand_of(own, want, keys);
    let plain = match want {
        // One of the app's own is clicked by the app.
        Want::Click(Button::Left) if is_control => return Answer::Keeps,
        Want::Click(Button::Left) => {
            let is_pressed = matches!(
                look.does.as_deref(),
                Some(Behaviour::Press | Behaviour::Toggle { .. } | Behaviour::Pick { .. })
            );
            let is_plain = own.what.action(On::Click).is_some() || look.shows.is_some();
            match (is_pressed || is_plain, look.clip) {
                (true, _) => Answer::Click,
                // The app opens it.
                (false, Some(_)) => Answer::Keeps,
                (false, None) => Answer::No,
            }
        }
        Want::Double(Button::Left) if own.what.action(On::Open).is_some() => Answer::Open,
        Want::Double(Button::Left) if look.clip.is_some() => Answer::Keeps,
        Want::Drag(Button::Left) if turns(look) => Answer::Turn,
        Want::Drag(Button::Left) if look.drags.is_some() || look.clip.is_some() => Answer::Keeps,
        Want::Click(Button::Right) if !look.menu.is_empty() || look.clip.is_some() => Answer::Keeps,
        Want::Wheel | Want::Hover => Answer::No,
        _ if is_control => Answer::Keeps,
        _ => Answer::No,
    };
    let answer = hand.map_or(plain, Answer::Hand);
    match answer {
        Answer::No => Answer::No,
        _ if !own.can_be_used => Answer::Keeps,
        _ => answer,
    }
}

/// The hand of its own that `own` has for it, whether it can be used now or not.
fn hand_of<'d>(own: &Taker<'d>, want: Want, keys: Keys) -> Option<&'d Hand> {
    let hands = &own.what.look().hands;
    hands.get(answering(hands, |gesture| want.is(gesture), keys)?)
}

/// Who of `chain`, from the innermost, hears it.
fn hears<'d>(chain: &[Taker<'d>], want: Want, keys: Keys) -> Option<(Taker<'d>, Answer<'d>)> {
    let found = chain.iter().map(|own| (*own, ask(own, want, keys)));
    found.into_iter().find(|(_, answer)| !matches!(answer, Answer::No))
}

/// What the hand is in the middle of.
///
/// An add-on numbers its actions anew in each view it shows. So what is told in a later frame than
/// it was done in, a click that waits for a second one or the pointer that leaves, is looked up
/// again by who it was for; the end of a drag finds its handler by its grip.
///
/// **Bound**: one press, one click a second one could follow, one hover.
#[derive(Debug, Default)]
pub(crate) struct Hands {
    down: Option<Down>,
    clicked: Option<Clicked>,
    waiting: Option<(f64, Act)>,
    over: Option<Id>,
    grips: u32,
}

#[derive(Debug)]
struct Down {
    button: Button,
    keys: Keys,
    from: Pos,
    at: Pos,
    since: f64,
    /// Who was under the press, from the innermost.
    who: Vec<Id>,
    is_still: bool,
    /// It was a hold, or something is carried away with it: letting go is no click.
    is_spent: bool,
    drag: Option<Drag>,
}

impl Down {
    /// `who` is turned from where the press was.
    fn turns(&mut self, who: Id, done: &mut Done) {
        self.drag = Some(Drag { who, heard: None });
        let Self { button, keys, from, .. } = *self;
        done.acts.push(Act { who, did: Did::Turn(Phase::Start), at: from, from, button, keys });
    }
}

#[derive(Debug)]
struct Drag {
    who: Id,
    /// `None` for one that is turned.
    heard: Option<Heard>,
}

#[derive(Debug)]
struct Clicked {
    who: Option<Id>,
    button: Button,
    at: Pos,
    since: f64,
}

/// What came of a frame.
#[derive(Debug, Default)]
pub(crate) struct Done {
    pub acts: Vec<Act>,
    /// In so many seconds something is due.
    pub due: Option<f64>,
}

impl Done {
    fn due_in(&mut self, seconds: f64) {
        self.due = Some(self.due.map_or(seconds, |own| own.min(seconds)));
    }
}

fn far(from: Pos, to: Pos) -> f32 {
    (to.x - from.x).hypot(to.y - from.y)
}

/// Whom something could be for.
#[derive(Clone, Copy)]
pub(crate) struct Whom<'a, 'd> {
    /// Who is under the pointer there, from the innermost.
    pub under: &'a [Taker<'d>],
    /// Anybody of this frame.
    pub find: &'a dyn Fn(Id) -> Option<Taker<'d>>,
    /// A click there is a link's.
    pub is_kept: bool,
}

impl<'d> Whom<'_, 'd> {
    /// Those of a press that are there still.
    fn of(&self, who: &[Id]) -> Vec<Taker<'d>> {
        who.iter().filter_map(|own| (self.find)(*own)).collect()
    }
}

impl Hands {
    /// Whether this one is pressed.
    pub fn presses(&self, id: Id) -> bool {
        self.down.as_ref().is_some_and(|own| own.drag.is_none() && own.who.contains(&id))
    }

    /// Who is dragged or turned, and since where.
    pub fn dragged(&self) -> Option<Id> {
        self.down.as_ref()?.drag.as_ref().map(|own| own.who)
    }

    /// Who of those under the pointer hears its wheel.
    pub fn wheel(over: &[Taker<'_>]) -> Option<Id> {
        match hears(over, Want::Wheel, Keys::default()) {
            Some((own, Answer::Hand(_))) => Some(own.id),
            _ => None,
        }
    }

    /// Whether anything is held down: then nobody else is hovered.
    pub fn holds(&self) -> Option<&[Id]> {
        self.down.as_ref().map(|own| own.who.as_slice())
    }

    /// Takes in one event and who is under it.
    pub fn take(&mut self, event: Event, whom: Whom<'_, '_>, now: f64, done: &mut Done) {
        // A single click that no second one followed was before this.
        if self.waiting.as_ref().is_some_and(|(due, _)| *due < now) {
            done.acts.extend(self.waited(whom));
        }
        match event {
            Event::Pressed(button, at, keys) => {
                self.press((button, at, keys), whom.under, now, done);
            }
            Event::Moved(at) => self.go(at, whom, done),
            Event::Released(button, at, keys) => {
                if self.down.as_ref().is_some_and(|own| own.button == button) {
                    self.go(at, whom, done);
                    self.let_go((at, keys), whom, now, done);
                }
            }
            Event::Turned(by, at, keys) => {
                if let Some((own, Answer::Hand(hand))) = hears(whom.under, Want::Wheel, keys) {
                    let did = Did::Wheel(Heard::of(hand), by);
                    let button = Button::default();
                    done.acts.push(Act { who: own.id, did, at, from: at, button, keys });
                }
            }
            Event::Gone => self.cancel(done),
        }
    }

    /// The click that waited for a second one, for who was clicked.
    fn waited(&mut self, whom: Whom<'_, '_>) -> Option<Act> {
        let (_, act) = self.waiting.take()?;
        let own = (whom.find)(act.who).filter(|own| own.can_be_used)?;
        let hand = hand_of(&own, Want::Single(act.button), act.keys)?;
        Some(Act { did: Did::Hand(Heard::of(hand), Phase::Whole), ..act })
    }

    fn act((own, answer): (Taker<'_>, Answer<'_>), like: &Down) -> Option<Act> {
        let did = match answer {
            Answer::Hand(hand) => Did::Hand(Heard::of(hand), Phase::Whole),
            Answer::Click => Did::Click,
            Answer::Open => Did::Open,
            Answer::Turn | Answer::Keeps | Answer::No => return None,
        };
        let Down { button, keys, from, at, .. } = *like;
        Some(Act { who: own.id, did, at, from, button, keys })
    }

    fn press(
        &mut self,
        (button, at, keys): (Button, Pos, Keys),
        chain: &[Taker<'_>],
        now: f64,
        done: &mut Done,
    ) {
        if self.down.is_some() {
            return;
        }
        let who = chain.iter().map(|own| own.id).collect();
        let (is_still, is_spent) = (true, false);
        let mut down =
            Down { button, keys, from: at, at, since: now, who, is_still, is_spent, drag: None };
        if let Some(own) = hears(chain, Want::Press(button), keys) {
            done.acts.extend(Self::act(own, &down));
        }
        // A knob is turned from the press on: a place on a track is a number already.
        if let Some((own, Answer::Turn)) = hears(chain, Want::Drag(button), keys) {
            let is_inside = |one: &&Taker<'_>| one.id != own.id;
            let inside: Vec<Taker<'_>> = chain.iter().take_while(is_inside).copied().collect();
            let first = [
                Want::Click(button),
                Want::Single(button),
                Want::Double(button),
                Want::Hold(button),
            ];
            if first.into_iter().all(|want| hears(&inside, want, keys).is_none()) {
                down.turns(own.id, done);
            }
        }
        self.down = Some(down);
    }

    fn go(&mut self, at: Pos, whom: Whom<'_, '_>, done: &mut Done) {
        let Some(down) = &mut self.down else { return };
        down.at = at;
        let Down { button, keys, from, .. } = *down;
        if let Some(Drag { who, heard }) = &down.drag {
            let did = match heard {
                Some(heard) => Did::Hand(heard.clone(), Phase::Move),
                None => Did::Turn(Phase::Move),
            };
            done.acts.push(Act { who: *who, did, at, from, button, keys });
            return;
        }
        if !down.is_still || far(from, at) <= MOVED {
            return;
        }
        down.is_still = false;
        if down.is_spent {
            return;
        }
        // A quick hand has left whom the press was for by now.
        let pressed = whom.of(&down.who);
        let heard = hears(&pressed, Want::Drag(button), keys);
        if let Some((own, Answer::Hand(hand))) = heard {
            self.grips = self.grips.wrapping_add(1).max(1);
            let heard = Heard { grip: self.grips, ..Heard::of(hand) };
            let start = Act {
                who: own.id,
                did: Did::Hand(heard.clone(), Phase::Start),
                at: from,
                from,
                button,
                keys,
            };
            let did = Did::Hand(heard.clone(), Phase::Move);
            done.acts.extend([start, Act { who: own.id, did, at, from, button, keys }]);
            down.drag = Some(Drag { who: own.id, heard: Some(heard) });
        } else if let Some((own, Answer::Turn)) = heard {
            down.turns(own.id, done);
            let did = Did::Turn(Phase::Move);
            done.acts.push(Act { who: own.id, did, at, from, button, keys });
        } else if let Some((own, Answer::Keeps)) = heard {
            let look = own.what.look();
            let is_carried = look.drags.is_some() || look.clip.is_some();
            down.is_spent = own.can_be_used && is_carried;
        }
    }

    fn let_go(&mut self, (at, keys): (Pos, Keys), whom: Whom<'_, '_>, now: f64, done: &mut Done) {
        let Some(down) = self.down.take() else { return };
        let Down { button, from, .. } = down;
        if let Some(Drag { who, heard }) = &down.drag {
            let did = match heard {
                Some(heard) => Did::Hand(heard.clone(), Phase::End),
                None => Did::Turn(Phase::End),
            };
            done.acts.push(Act { who: *who, did, at, from, button, keys });
        } else if !down.is_spent && !whom.is_kept {
            let is_pressed = |own: &&Taker<'_>| down.who.contains(&own.id);
            let both: Vec<Taker<'_>> = whom.under.iter().filter(is_pressed).copied().collect();
            self.click(&down, Whom { under: &both, ..whom }, now, done);
        }
        if let Some(own) = hears(&whom.of(&down.who), Want::Release(button), down.keys) {
            done.acts.extend(Self::act(own, &down));
        }
    }

    /// A click on those of `whom` that were under the press too.
    fn click(&mut self, down: &Down, whom: Whom<'_, '_>, now: f64, done: &mut Done) {
        let Down { button, keys, at, .. } = *down;
        let chain = whom.under;
        let who = chain.first().map(|own| own.id);
        let before = self.clicked.take().filter(|own| {
            own.button == button
                && own.who == who
                && now - own.since <= AGAIN
                && far(own.at, at) <= 2.0 * MOVED
        });
        if before.is_none() {
            // This one is no second one: the one before it stays single.
            done.acts.extend(self.waited(whom));
        } else if let Some(own) = hears(chain, Want::Double(button), keys) {
            self.waiting = None;
            done.acts.extend(Self::act(own, down));
            return;
        }
        if let Some(own) = hears(chain, Want::Click(button), keys) {
            done.acts.extend(Self::act(own, down));
        }
        if let Some(own) = hears(chain, Want::Single(button), keys) {
            let act = Self::act(own, down);
            self.waiting = act.map(|act| (now + AGAIN, act));
        }
        self.clicked = Some(Clicked { who, button, at, since: now });
    }

    fn cancel(&mut self, done: &mut Done) {
        let Some(down) = self.down.take() else { return };
        let Some(Drag { who, heard }) = down.drag else { return };
        let did = match heard {
            Some(heard) => Did::Hand(heard, Phase::Cancel),
            None => Did::Turn(Phase::Cancel),
        };
        let Down { button, keys, from, at, .. } = down;
        done.acts.push(Act { who, did, at, from, button, keys });
    }

    /// After the events of a frame: what time brings, and what the pointer rests on, `at` a place.
    pub fn rest(&mut self, whom: Whom<'_, '_>, at: Option<Pos>, now: f64, done: &mut Done) {
        let pressed = self.down.as_ref().map_or_default(|own| whom.of(&own.who));
        if let Some(who) = self.dragged()
            && !pressed.iter().any(|own| own.id == who)
        {
            self.cancel(done);
        }
        let held = self.down.as_ref().filter(|own| own.is_still && !own.is_spent);
        let held = held.filter(|own| own.drag.is_none()).and_then(|down| {
            let (own, answer) = hears(&pressed, Want::Hold(down.button), down.keys)?;
            let Answer::Hand(hand) = answer else { return None };
            let Gesture::Hold { ms, .. } = hand.what else { return None };
            Some((own, hand, f64::from(ms) / 1000.0 - (now - down.since)))
        });
        if let Some((own, hand, left)) = held {
            if left > 0.0 {
                done.due_in(left);
            } else if let Some(mut down) = self.down.take() {
                done.acts.extend(Self::act((own, Answer::Hand(hand)), &down));
                down.is_spent = true;
                self.down = Some(down);
            }
        }
        match self.waiting.as_ref().map(|(due, _)| due - now) {
            Some(left) if left > 0.0 => done.due_in(left),
            Some(_) => done.acts.extend(self.waited(whom)),
            None => {}
        }
        self.hover(whom, at, done);
    }

    fn hover(&mut self, whom: Whom<'_, '_>, at: Option<Pos>, done: &mut Done) {
        let none = Keys::default();
        let own = match hears(whom.under, Want::Hover, none) {
            Some((own, Answer::Hand(_))) => Some(own),
            _ => None,
        };
        let now = own.map(|own| own.id);
        let before = std::mem::replace(&mut self.over, now);
        if before == now {
            return;
        }
        let at = at.unwrap_or_default();
        let left = before.and_then(|before| (whom.find)(before));
        for (own, is_over) in [(left, false), (own, true)] {
            let Some(own) = own else { continue };
            let Some(hand) = hand_of(&own, Want::Hover, none) else { continue };
            let did = Did::Over(Heard::of(hand), is_over);
            let button = Button::default();
            done.acts.push(Act { who: own.id, did, at, from: at, button, keys: none });
        }
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::view::{Held, Kind, Need, Node, Range, Reaction};

    use super::*;

    const LEFT: Button = Button::Left;
    const NONE: Keys = Keys { ctrl: false, shift: false, alt: false };

    fn hand(what: Gesture, action: u32) -> Hand {
        Hand { what, action: Some(action), ..Hand::default() }
    }

    fn node(hands: Vec<Hand>) -> Node {
        let mut own = Node::from(Kind::Row);
        own.look.hands = hands;
        own
    }

    fn at(x: f32) -> Pos {
        Pos::new(x, 0.0)
    }

    /// What happens to `chain` (the innermost first) step by step: a time, and what the hand does
    /// then, or nothing. What was heard, by the number of its action and how.
    fn heard(chain: &[&Node], steps: &[(f64, Option<Event>)]) -> Vec<String> {
        let takers: Vec<Taker<'_>> = chain
            .iter()
            .enumerate()
            .map(|(at, own)| Taker { at, id: Id::of(at), what: What::Node(own), can_be_used: true })
            .collect();
        let find = |id| takers.iter().find(|own| own.id == id).copied();
        let whom = Whom { under: &takers, find: &find, is_kept: false };
        let mut hands = Hands::default();
        let mut said = Vec::new();
        for (now, event) in steps {
            let mut done = Done::default();
            if let Some(event) = event {
                hands.take(*event, whom, *now, &mut done);
            }
            hands.rest(whom, Some(at(0.0)), *now, &mut done);
            said.extend(done.acts.into_iter().map(|act| match act.did {
                Did::Hand(own, Phase::Whole) => format!("{}", own.action.unwrap()),
                Did::Hand(own, phase) => {
                    format!("{} {phase:?} {}", own.action.unwrap(), act.at.x - act.from.x)
                }
                Did::Over(own, is_over) => format!("{} over {is_over}", own.action.unwrap()),
                Did::Wheel(own, [_, down]) => format!("{} wheel {down}", own.action.unwrap()),
                Did::Turn(phase) => format!("turn {phase:?} {}", act.at.x),
                other => format!("{other:?}"),
            }));
        }
        said
    }

    fn press(now: f64, x: f32) -> (f64, Option<Event>) {
        (now, Some(Event::Pressed(LEFT, at(x), NONE)))
    }

    fn release(now: f64, x: f32) -> (f64, Option<Event>) {
        (now, Some(Event::Released(LEFT, at(x), NONE)))
    }

    fn go(now: f64, x: f32) -> (f64, Option<Event>) {
        (now, Some(Event::Moved(at(x))))
    }

    #[test]
    fn one_two_long_and_far_are_told_apart() {
        let all = node(vec![
            hand(Gesture::Click(LEFT), 1),
            hand(Gesture::Single(LEFT), 2),
            hand(Gesture::Double(LEFT), 3),
            hand(Gesture::Hold { button: LEFT, ms: 500 }, 4),
            hand(Gesture::Drag { button: LEFT, has_path: false }, 5),
            hand(Gesture::Press(LEFT), 6),
            hand(Gesture::Release(LEFT), 7),
        ]);
        let cases: [(&str, Vec<_>, &[&str]); 5] = [
            (
                "a click",
                vec![press(0.0, 0.0), release(0.1, 1.0), (0.6, None)],
                &["6", "1", "7", "2"],
            ),
            (
                "two of them",
                vec![
                    press(0.0, 0.0),
                    release(0.1, 0.0),
                    press(0.2, 0.0),
                    release(0.3, 0.0),
                    (2.0, None),
                ],
                &["6", "1", "7", "6", "3", "7"],
            ),
            (
                "two that are far apart in time",
                vec![
                    press(0.0, 0.0),
                    release(0.1, 0.0),
                    press(1.0, 0.0),
                    release(1.1, 0.0),
                    (9.0, None),
                ],
                &["6", "1", "7", "2", "6", "1", "7", "2"],
            ),
            (
                "a hold is no click",
                vec![
                    press(0.0, 0.0),
                    (0.4, None),
                    (0.5, None),
                    (0.9, None),
                    release(1.0, 0.0),
                    (9.0, None),
                ],
                &["6", "4", "7"],
            ),
            (
                "neither is a drag",
                vec![
                    press(0.0, 0.0),
                    go(0.1, 3.0),
                    go(0.2, 9.0),
                    go(0.9, 20.0),
                    release(1.0, 20.0),
                ],
                &["6", "5 Start 0", "5 Move 9", "5 Move 20", "5 Move 20", "5 End 20", "7"],
            ),
        ];
        for (name, steps, expected) in cases {
            assert_eq!(heard(&[&all], &steps), expected, "{name}");
        }
    }

    #[test]
    fn the_innermost_that_has_the_gesture_hears_it_alone() {
        let text = node(vec![hand(Gesture::Hover, 1)]);
        let button = Node { on: vec![Reaction { on: On::Click, action: 9 }], ..Kind::Row.into() };
        let card = node(vec![
            hand(Gesture::Click(LEFT), 2),
            hand(Gesture::Click(Button::Middle), 3),
            hand(Gesture::Hover, 4),
        ]);
        let click = [press(0.0, 0.0), release(0.1, 0.0)];
        assert_eq!(heard(&[&text, &card], &click), ["1 over true", "2"]);
        assert_eq!(heard(&[&button, &card], &click), ["4 over true", "Click"]);
        let middle = [
            (0.0, Some(Event::Pressed(Button::Middle, at(0.0), NONE))),
            (0.1, Some(Event::Released(Button::Middle, at(0.0), NONE))),
        ];
        assert_eq!(heard(&[&button, &card], &middle), ["4 over true", "3"]);
        // The app's own button answers every button of the mouse on it, by itself.
        let own = Kind::Toggle { label: "sound".into(), is_on: false }.into();
        assert_eq!(heard(&[&own, &card], &click), ["4 over true"]);
        assert_eq!(heard(&[&own, &card], &middle), ["4 over true"]);
        let mut unused = card;
        unused.look.disabled_because = Some("later".into());
        let chain = [Taker { at: 0, id: Id::of(0), what: What::Node(&unused), can_be_used: false }];
        assert!(!matches!(hears(&chain, Want::Click(LEFT), NONE), Some((_, Answer::Hand(_)))));
    }

    #[test]
    fn the_keys_of_the_press_count_and_a_shaky_hand_still_clicks() {
        let held = |action, ctrl| {
            let held = Held { ctrl, ..Held::default() };
            Hand { held, ..hand(Gesture::Click(LEFT), action) }
        };
        let own = node(vec![held(1, Need::Any), held(2, Need::Yes)]);
        let ctrl = Keys { ctrl: true, ..NONE };
        let steps =
            [(0.0, Some(Event::Pressed(LEFT, at(0.0), ctrl))), go(0.1, 30.0), release(0.2, 30.0)];
        assert_eq!(heard(&[&own], &steps), ["2"]);
    }

    #[test]
    fn what_is_carried_and_put_back_is_not_clicked() {
        let mut own = node(vec![hand(Gesture::Click(LEFT), 1)]);
        own.look.drags = Some("a clip".to_owned());
        assert_eq!(heard(&[&own], &[press(0.0, 0.0), go(0.1, 30.0), release(0.2, 1.0)]), [""; 0]);
        assert_eq!(heard(&[&own], &[press(0.0, 0.0), go(0.1, 3.0), release(0.2, 3.0)]), ["1"]);
    }

    #[test]
    fn a_drag_that_is_lost_is_cancelled_and_a_knob_turns_from_the_press_on() {
        let drag = hand(Gesture::Drag { button: LEFT, has_path: false }, 1);
        let own = node(vec![drag]);
        let steps = [press(0.0, 0.0), go(0.1, 9.0), (0.2, Some(Event::Gone)), release(0.3, 9.0)];
        assert_eq!(heard(&[&own], &steps), ["1 Start 0", "1 Move 9", "1 Cancel 9"]);
        let mut knob = node(Vec::new());
        knob.look.does = Some(Box::new(Behaviour::Range(Range::default())));
        let steps = [press(0.0, 5.0), go(0.1, 6.0), release(0.2, 6.0)];
        let expected = ["turn Start 5", "turn Move 6", "turn Move 6", "turn End 6"];
        assert_eq!(heard(&[&knob], &steps), expected);
        // A mark on a timeline is clicked; a drag that begins on it goes through the timeline.
        let mark = node(vec![hand(Gesture::Click(LEFT), 2)]);
        assert_eq!(heard(&[&mark, &knob], &steps), ["2"]);
        // So is one that hears one click and two of them apart, or that it is held.
        let both = node(vec![hand(Gesture::Single(LEFT), 3), hand(Gesture::Double(LEFT), 4)]);
        let held = node(vec![hand(Gesture::Hold { button: LEFT, ms: 500 }, 5)]);
        for mark in [&both, &held] {
            assert_eq!(heard(&[mark, &knob], &steps[..1]), [""; 0], "the press turns nothing");
        }
        let steps = [press(0.0, 5.0), go(0.1, 15.0), release(0.2, 15.0)];
        let expected = ["turn Start 5", "turn Move 15", "turn Move 15", "turn End 15"];
        assert_eq!(heard(&[&mark, &knob], &steps), expected);
        // What was dragged is not there any more.
        let mut hands = Hands::default();
        let taker = Taker { at: 0, id: Id::of(0), what: What::Node(&own), can_be_used: true };
        let mut done = Done::default();
        let find = |id| (id == taker.id).then_some(taker);
        let there = Whom { under: &[taker], find: &find, is_kept: false };
        // It is dragged although the hand has left it by the next frame.
        hands.take(Event::Pressed(LEFT, at(0.0), NONE), there, 0.0, &mut done);
        let left = Whom { under: &[], ..there };
        hands.take(Event::Moved(at(900.0)), left, 0.0, &mut done);
        assert_eq!(hands.dragged(), Some(taker.id));
        done.acts.clear();
        hands.rest(Whom { under: &[], find: &|_| None, is_kept: false }, None, 0.1, &mut done);
        assert!(matches!(done.acts.as_slice(), [Act { did: Did::Hand(_, Phase::Cancel), .. }]));
        assert_eq!(hands.dragged(), None);
    }
}
