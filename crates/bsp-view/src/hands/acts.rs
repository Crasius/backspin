//! What becomes of the user's hands in a view: what a node does then in the app, and what the add-on
//! hears.
//!
//! When all of a frame is drawn ([`View::finish`]) the hands of the frame go to who was under them.
//! So a click never depends on who was asked first, and works the same whatever paints the view.
//!
//! **What goes on is told as fast as the add-on listens** ([`Flow`]): the middle of a drag waits
//! until the add-on has answered to the one before, and then only the newest is sent. Its start and
//! its end are always sent.

use backspin_contract::packed::Packed;
use backspin_contract::view::{
    Behaviour, Button, Effect, Gesture, HandAt, Heard as Told, Keys, Look, On, Phase, Place as At,
    Value, answering,
};

use super::under::Under;
use super::{Act, Did, Done, Hands, Heard, Taker, Whom};
use crate::alive::{Entry, What};
use crate::geometry::Pos;
use crate::id::Id;
use crate::stage::Stage;
use crate::view::View;

/// What goes on between a start and an end (module doc).
#[derive(Debug)]
pub(crate) struct Flow {
    pub(super) who: Id,
    pub(super) action: Option<u32>,
    /// [`View::answers`] when it was sent last.
    pub(super) sent_at: u64,
    pub(super) is_new: bool,
    pub(super) what: Goes,
}

#[derive(Debug)]
pub(super) enum Goes {
    /// The newest place, where it was when it was sent last, and all places since.
    Drag {
        hand: Box<HandAt>,
        sent: [f32; 2],
        path: Vec<[f32; 2]>,
    },
    Turn(Value),
}

impl Flow {
    /// What the add-on hears now, as `phase` of it.
    pub(super) fn says(&mut self, phase: Phase) -> Value {
        self.is_new = false;
        match &mut self.what {
            Goes::Turn(value) => value.clone(),
            Goes::Drag { hand, sent, path } => {
                let by = [hand.at[0] - sent[0], hand.at[1] - sent[1]];
                *sent = hand.at;
                let path = thinned(std::mem::take(path));
                Value::Hand(HandAt { by, path, phase, ..HandAt::clone(hand) })
            }
        }
    }
}

/// At most as many places as a message holds, the last one always.
fn thinned(all: Vec<[f32; 2]>) -> Packed<At> {
    let every = all.len().div_ceil(HandAt::PLACES).max(1);
    let last = all.len().wrapping_sub(1);
    let kept = all.into_iter().enumerate().filter(|(at, _)| (last - at).is_multiple_of(every));
    kept.map(|(_, at)| At(at)).collect()
}

#[expect(clippy::multiple_inherent_impl, reason = "what the hands do stands in files of its own")]
impl<'d, S: Stage<'d>> View<'d, S> {
    /// All of it is drawn: what the hands did goes to who was under them, time goes on, and what is
    /// under way asks for another frame.
    pub fn finish(&mut self, on: &mut S::Floor) {
        if !self.alive.is_on {
            self.moves(on);
            return;
        }
        let now = self.alive.world.now;
        let Under { events, pointer, tops, .. } = &mut self.under;
        let (events, pointer, tops) = (std::mem::take(events), *pointer, std::mem::take(tops));
        let chain = |top: Option<usize>| -> Vec<Taker<'d>> {
            self.alive.chain(top).map(|(at, own)| self.taker(at, own)).collect()
        };
        let find = |id: Id| {
            // One that was not drawn is not there.
            let at = self.alive.with_id(id).filter(|at| self.under.places.contains_key(at))?;
            Some(self.taker(at, self.alive.entry(at)?))
        };
        let mut done = Done::default();
        let over = chain(tops.last().and_then(|own| own.0));
        let mut hands = std::mem::take(&mut self.alive.kept().hands);
        for (event, (top, is_kept)) in events.iter().zip(&tops) {
            let whom = Whom { under: &chain(*top), find: &find, is_kept: *is_kept };
            hands.take(*event, whom, now, &mut done);
        }
        let whom = Whom { under: &over, find: &find, is_kept: false };
        hands.rest(whom, pointer, now, &mut done);
        let wheel = Hands::wheel(&over).or_else(|| {
            // What has the keyboard and is turned takes the wheel over it.
            let focus = self.under.focus?;
            let own = over.iter().find(|own| own.at == focus)?;
            matches!(own.what.look().does.as_deref(), Some(Behaviour::Range(_))).then_some(own.id)
        });
        {
            let mut kept = self.alive.kept();
            (kept.hands, kept.wheel) = (hands, wheel);
        }
        self.wheel(on, &events, &over);
        let is_new = !done.acts.is_empty();
        for act in done.acts {
            self.done(on, &act);
        }
        self.point(&over, pointer);
        let has_typed = self.typed(on) || self.moves(on);
        self.flows();
        self.walks();
        let ticked = {
            let mut kept = self.alive.kept();
            if self.alive.world.is_still {
                kept.lives.stand_still();
            }
            kept.lives.tick(now)
        };
        for told in ticked.heard {
            self.tell(told);
        }
        self.alive.end();
        let due = done.due.into_iter().chain(self.due.take());
        let is_moving = is_new || has_typed || ticked.is_moving || self.alive.is_moving;
        let due = if is_moving { Some(0.0) } else { due.reduce(f64::min) };
        if let Some(due) = due {
            self.stage.again(on, due);
        }
    }

    pub(super) fn tell(&mut self, (action, value): Told) {
        self.stage.send(action, value, false);
    }

    /// Does what a hand does in the app by itself.
    pub(crate) fn does(&mut self, effects: &[Effect]) {
        // What was drawn before it shows it in the next frame.
        self.alive.is_moving |= !effects.is_empty();
        for effect in effects {
            let told = self.alive.kept().lives.does(effect, self.alive.world.now);
            if let Some(told) = told {
                self.tell(told);
            }
        }
    }

    /// What `act` is, where it was, for who heard it.
    pub(super) fn hand_at(&self, act: &Act, phase: Phase, grip: u32) -> HandAt {
        let at = self.alive.with_id(act.who);
        let place = at.and_then(|at| self.under.places.get(&at));
        // One that is gone keeps where it was.
        let Some(place) = place else {
            let kept = self.alive.kept();
            let before = kept.flow.as_ref().filter(|own| own.who == act.who);
            let last = before.and_then(|own| match &own.what {
                Goes::Drag { hand, .. } => Some(HandAt::clone(hand)),
                Goes::Turn(_) => None,
            });
            return HandAt { phase, grip, keys: act.keys, ..last.unwrap_or_default() };
        };
        let ((at, part), (from, _)) = (place.of(act.at), place.of(act.from));
        let Act { button, keys, .. } = *act;
        let over = self.key_over(act.who).to_owned();
        HandAt { at, part, over, from, phase, button, keys, grip, ..HandAt::default() }
    }

    /// The key of the topmost the pointer is on that has one, besides `who` and what is in it.
    fn key_over(&self, who: Id) -> &'d str {
        let all = self.under.over.iter().rev();
        let mut others = all.filter(|at| self.alive.chain(Some(**at)).all(|own| own.1.id != who));
        others.find_map(|at| self.alive.entry(*at)?.what.key()).unwrap_or_default()
    }

    /// Where a key clicks: the stop the arrows went to, and the middle of what has none.
    fn clicked_at(&self, at: usize, look: &Look) -> Pos {
        let Some(place) = self.under.places.get(&at) else { return Pos::default() };
        let kept = self.alive.kept();
        let stop = kept.lives.stop(&look.group, self.alive.world.now);
        stop.map_or_else(|| place.middle(), |stop| place.at(stop))
    }

    fn done(&mut self, on: &S::Floor, act: &Act) {
        let at = self.alive.with_id(act.who);
        match &act.did {
            Did::Click => {
                if let Some(at) = at {
                    self.click_on(on, at, act.keys);
                }
            }
            Did::Open => {
                if let Some(own) = at.and_then(|at| self.alive.entry(at)) {
                    self.sends(own.what, On::Open, Value::None);
                }
            }
            Did::Over(heard, is_over) => {
                if *is_over {
                    self.does(&heard.does);
                }
                if let Some(action) = heard.action {
                    self.stage.send(action, Value::Bool(*is_over), true);
                }
            }
            Did::Wheel(heard, by) => {
                self.does(&heard.does);
                if let Some(action) = heard.action {
                    let hand = HandAt { by: *by, ..self.hand_at(act, Phase::Whole, 0) };
                    self.stage.send(action, Value::Hand(hand), false);
                }
            }
            Did::Hand(heard, phase) => self.hand(act, heard, *phase),
            Did::Turn(phase) => {
                if let Some(at) = at {
                    self.turn(on, at, act, *phase);
                }
            }
        }
    }

    fn hand(&mut self, act: &Act, heard: &Heard, phase: Phase) {
        let hand = self.hand_at(act, phase, heard.grip);
        if matches!(phase, Phase::Whole | Phase::Start) {
            self.does(&heard.does);
        }
        let Some(action) = heard.action else { return };
        match phase {
            Phase::Whole => self.stage.send(action, Value::Hand(hand), false),
            Phase::Start => {
                self.stage.send(action, Value::Hand(hand.clone()), false);
                let (sent, path) = (hand.at, Vec::new());
                let flow = Flow {
                    who: act.who,
                    action: Some(action),
                    sent_at: self.answers,
                    is_new: false,
                    what: Goes::Drag { hand: Box::new(hand), sent, path },
                };
                self.alive.kept().flow = Some(flow);
            }
            Phase::Move | Phase::End | Phase::Cancel | Phase::Newer => {
                let has_path = heard.has_path;
                let last = {
                    let mut kept = self.alive.kept();
                    let Some(flow) = &mut kept.flow else { return };
                    if let Goes::Drag { hand: newest, path, .. } = &mut flow.what {
                        if has_path && newest.at.map(f32::to_bits) != hand.at.map(f32::to_bits) {
                            path.push(hand.at);
                        }
                        // It keeps where the drag began by the node as it stood then.
                        let from = newest.from;
                        **newest = HandAt { from, ..hand };
                    }
                    flow.is_new = true;
                    if phase == Phase::Move {
                        return;
                    }
                    let last = flow.says(phase);
                    kept.flow = None;
                    last
                };
                self.stage.send(action, last, false);
            }
        }
    }

    /// Sends what goes on when the add-on is done with what it heard before.
    fn flows(&mut self) {
        let answers = self.answers;
        let next = self.alive.kept().flow.as_mut().and_then(|flow| {
            let is_due = flow.is_new && flow.sent_at != answers;
            is_due.then(|| {
                flow.sent_at = answers;
                Some((flow.action?, flow.says(Phase::Move)))
            })
        });
        if let Some((action, value)) = next.flatten() {
            self.stage.send(action, value, true);
        }
    }

    /// A click with the left button, or Enter or Space, on the entry `at`.
    /// Whether the add-on hears of it.
    pub(crate) fn click_on(&mut self, on: &S::Floor, at: usize, keys: Keys) -> bool {
        let Some(Entry { id, what, .. }) = self.alive.entry(at) else { return false };
        if !self.can_be_used(at) {
            return false;
        }
        let look = what.look();
        let hand = answering(&look.hands, |own| *own == Gesture::Click(Button::Left), keys);
        if let Some(hand) = hand.and_then(|at| look.hands.get(at)) {
            self.does(&hand.does);
            let Some(action) = hand.action else { return false };
            let middle = self.clicked_at(at, look);
            let did = Did::Click;
            let act = Act { who: id, did, at: middle, from: middle, button: Button::Left, keys };
            let hand = self.hand_at(&act, Phase::Whole, 0);
            self.stage.send(action, Value::Hand(hand), false);
            return true;
        }
        match look.does.as_deref() {
            Some(Behaviour::Toggle { is_on }) => {
                let theirs = *is_on;
                let now = Some(self.shown(on, id, &theirs) != Some(true));
                self.changed(on, id, (&theirs, now));
                self.sends(what, On::Change, Value::Bool(now == Some(true)))
            }
            _ => match what {
                What::Node(node) => {
                    let is_heard = self.clicked(on, node);
                    if let Some(place) = self.under.places.get(&at).filter(|_| is_heard) {
                        self.stage.opens_under(id, place.rect);
                    }
                    is_heard
                }
                What::Part(_) => self.sends(what, On::Click, Value::None),
            },
        }
    }

    /// Sends what an entry has for `on`; whether it has something.
    fn sends(&mut self, what: What<'d>, on: On, value: Value) -> bool {
        let Some(action) = what.action(on) else { return false };
        self.stage.send(action, value, false);
        true
    }

    /// Values that follow the pointer over what is called so.
    fn point(&mut self, over: &[Taker<'d>], pointer: Option<Pos>) {
        let left_at = self.alive.kept().left_at.take();
        let Some(pointer) = pointer else { return };
        if left_at == Some(pointer) {
            self.alive.kept().left_at = left_at;
            return;
        }
        let mut is_new = false;
        for own in over {
            let group = &own.what.look().group;
            if let Some(place) = self.under.places.get(&own.at).filter(|_| !group.is_empty()) {
                is_new |= self.alive.kept().lives.point(group, place.of(pointer).1);
            }
        }
        self.alive.is_moving |= is_new;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_path_is_thinned_and_keeps_its_end() {
        #[expect(clippy::cast_precision_loss, reason = "a few thousand")]
        let path = |count: usize| (0..count).map(|at| [at as f32, 0.0]).collect::<Vec<_>>();
        assert_eq!(thinned(path(3)).iter().count(), 3);
        let all: Vec<At> = thinned(path(5_000)).iter().copied().collect();
        assert!(all.len() <= HandAt::PLACES);
        assert_eq!(all.last(), Some(&At([4_999.0, 0.0])));
        assert_eq!(thinned(Vec::new()).iter().count(), 0);
    }
}
