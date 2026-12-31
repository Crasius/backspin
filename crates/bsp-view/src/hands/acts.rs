//! What becomes of the user's hands in a view: what a node does then in the app, and what the add-on
//! hears.
//!
//! When all of a frame is drawn ([`View::finish`]) the hands of the frame go to who was under them.
//! So a click never depends on who was asked first, and works the same whatever paints the view.
//!
//! **What goes on is told as fast as the add-on listens** ([`Flow`]): the middle of a drag waits
//! until the add-on is done with the one before ([`View::heard`]), whether it shows something new
//! then or not, and only the newest is sent. Its start and its end are always sent.

use backspin_contract::link::Cause;
use backspin_contract::packed::Packed;
use backspin_contract::view::{
    Behaviour, Button, Effect, Gesture, HandAt, Heard as Told, Keys, Lives, Look, Node, On, Phase,
    Place as At, Value, answering,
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
    /// [`View::heard`] when it was sent last.
    pub(super) sent_at: Option<u64>,
    pub(super) is_new: bool,
    /// Nothing is told before the hand lets go.
    pub(super) waits_for_the_end: bool,
    pub(super) what: Goes,
}

#[derive(Debug)]
pub(super) enum Goes {
    /// The newest place, where it was when it was sent last, and all places since. The add-on finds
    /// who hears it by the grip, whatever number `action` has in the view it shows by then.
    Drag {
        action: u32,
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
            Goes::Drag { hand, sent, path, .. } => {
                let by = [hand.at[0] - sent[0], hand.at[1] - sent[1]];
                *sent = hand.at;
                let path = thinned(std::mem::take(path));
                Value::Hand(HandAt { by, path, phase, ..HandAt::clone(hand) })
            }
        }
    }
}

/// One more place of a drag. While the add-on is busy they add up: then every second one goes, so
/// there are never more than two messages of them.
fn goes_to(path: &mut Vec<[f32; 2]>, at: [f32; 2]) {
    if path.len() >= 2 * HandAt::PLACES {
        let mut is_kept = false;
        path.retain(|_| {
            is_kept = !is_kept;
            is_kept
        });
    }
    path.push(at);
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
            // What a hand just started moves no more than what was there.
            kept.lives.stands_still(self.alive.world.is_still);
            kept.lives.tick(now)
        };
        for (action, value) in ticked.heard {
            self.stage.send(action, value, Cause::Page);
        }
        self.watches();
        self.alive.end();
        let due = done.due.into_iter().chain(self.due.take()).chain(ticked.due);
        let is_moving = is_new || has_typed || ticked.is_moving || self.alive.is_moving;
        let due = if is_moving { Some(0.0) } else { due.reduce(f64::min) };
        if let Some(due) = due {
            self.stage.again(on, due);
        }
    }

    pub(super) fn tell(&mut self, (action, value): Told) {
        self.stage.send(action, value, Cause::User);
    }

    /// Does what a hand does in the app by itself: a painter's menu has entries that say so too. What
    /// comes back is what the add-on hears then, in place of what the hand itself brings
    /// ([`Effect::Says`]).
    pub fn does(&mut self, effects: &[Effect]) -> Option<Value> {
        self.does_as(effects, Lives::does)
    }

    /// The same for the pointer that comes over something and for its wheel ([`Lives::does_in_passing`]).
    fn does_in_passing(&mut self, effects: &[Effect]) -> Option<Value> {
        self.does_as(effects, Lives::does_in_passing)
    }

    fn does_as(
        &mut self,
        effects: &[Effect],
        does: fn(&mut Lives, &Effect, f64) -> Option<Told>,
    ) -> Option<Value> {
        // What was drawn before it shows it in the next frame.
        self.alive.is_moving |= !effects.is_empty();
        let now = self.alive.world.now;
        let said = self.alive.kept().lives.says(effects, now);
        for effect in effects {
            let told = does(&mut self.alive.kept().lives, effect, now);
            if let Some(told) = told {
                self.tell(told);
            }
        }
        self.steers();
        said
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
                let said = if *is_over { self.does_in_passing(&heard.does) } else { None };
                if let Some(action) = heard.action {
                    let value = said.unwrap_or(Value::Bool(*is_over));
                    self.stage.send(action, value, Cause::Page);
                }
            }
            Did::Wheel(heard, by) => {
                let said = self.does_in_passing(&heard.does);
                if let Some(action) = heard.action {
                    let hand = HandAt { by: *by, ..self.hand_at(act, Phase::Whole, 0) };
                    self.stage.send(action, said.unwrap_or(Value::Hand(hand)), Cause::User);
                }
            }
            Did::Hand(heard, phase) => self.hand(act, heard, *phase),
            Did::Turn(phase) => {
                if let Some(at) = at {
                    self.turn(on, at, act, *phase);
                } else {
                    self.alive.kept().flow.take_if(|own| own.who == act.who);
                }
            }
        }
    }

    fn hand(&mut self, act: &Act, heard: &Heard, phase: Phase) {
        let hand = self.hand_at(act, phase, heard.grip);
        let begins = matches!(phase, Phase::Whole | Phase::Start);
        let said = if begins { self.does(&heard.does) } else { None };
        let Some(action) = heard.action else { return };
        match phase {
            Phase::Whole => {
                self.stage.send(action, said.unwrap_or(Value::Hand(hand)), Cause::User);
                if let Some(at) = self.alive.with_id(act.who) {
                    self.may_open_under(at);
                }
            }
            Phase::Start => {
                self.stage.send(action, said.unwrap_or(Value::Hand(hand.clone())), Cause::User);
                let (sent, path) = (hand.at, Vec::new());
                let flow = Flow {
                    who: act.who,
                    sent_at: Some(self.heard),
                    is_new: false,
                    waits_for_the_end: false,
                    what: Goes::Drag { action, hand: Box::new(hand), sent, path },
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
                            goes_to(path, hand.at);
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
                self.stage.send(action, last, Cause::User);
            }
        }
    }

    /// Sends what goes on when the add-on is done with what it heard before.
    fn flows(&mut self) {
        let heard = Some(self.heard);
        let next = {
            let mut kept = self.alive.kept();
            let is_due =
                |own: &&mut Flow| own.is_new && !own.waits_for_the_end && own.sent_at != heard;
            kept.flow.as_mut().filter(is_due).map(|flow| {
                flow.sent_at = heard;
                let action = match &flow.what {
                    Goes::Drag { action, .. } => Some(*action),
                    Goes::Turn(_) => None,
                };
                (flow.who, action, flow.says(Phase::Move))
            })
        };
        let Some((who, action, value)) = next else { return };
        // The add-on may have shown the view anew since, with other numbers.
        let turns = || self.alive.entry(self.alive.with_id(who)?)?.what.action(On::Change);
        if let Some(action) = action.or_else(turns) {
            self.stage.send(action, value, Cause::Page);
        }
    }

    /// What opens because of a click on the entry `at` stands under it.
    fn may_open_under(&mut self, at: usize) {
        let place = self.under.places.get(&at).map(|own| self.seen_at(own.rect));
        if let Some((entry, rect)) = self.alive.entry(at).zip(place) {
            self.stage.opens_under(entry.id.with("surface"), rect);
        }
    }

    /// Has the hand that `at` has for a click with these keys do what it does; whether the add-on
    /// hears of it. `None` for one without.
    pub(crate) fn click_of_its_own(&mut self, at: usize, keys: Keys) -> Option<bool> {
        let Entry { id, what, .. } = self.alive.entry(at)?;
        let look = what.look();
        let is_it = |own: &Gesture| *own == Gesture::Click(Button::Left);
        let hand = look.hands.get(answering(&look.hands, is_it, keys)?)?;
        if !self.can_be_used(at) {
            return Some(false);
        }
        let said = self.does(&hand.does);
        let Some(action) = hand.action else { return Some(false) };
        let middle = self.clicked_at(at, look);
        let did = Did::Click;
        let act = Act { who: id, did, at: middle, from: middle, button: Button::Left, keys };
        let hand = Value::Hand(self.hand_at(&act, Phase::Whole, 0));
        self.stage.send(action, said.unwrap_or(hand), Cause::User);
        Some(true)
    }

    /// Does what a click on a node does; whether the add-on hears of it, so that something may open
    /// under it ([`Stage::opens_under`]). For the painter's own controls: a hand of the node's own
    /// ([`backspin_contract::view::Hand`]) answers in place of its action.
    pub fn clicked(&mut self, on: &S::Floor, node: &Node) -> bool {
        let keys = self.stage.keys(on);
        self.clicked_with(on, node, keys)
    }

    /// Whether a hand can do something with `node`: neither it nor anything around it says why not.
    pub fn is_usable(&self, node: &Node) -> bool {
        self.alive.find(node).is_none_or(|at| self.can_be_used(at))
    }

    /// The same with these keys held: a shortcut that stands for the click holds its own.
    pub fn clicked_with(&mut self, on: &S::Floor, node: &Node, keys: Keys) -> bool {
        self.keeps_and_shows(on, node);
        let its_own = self.alive.find(node).and_then(|at| self.click_of_its_own(at, keys));
        its_own.unwrap_or_else(|| self.act(node, On::Click, Value::None))
    }

    /// A click with the left button, or Enter or Space, on the entry `at`.
    pub(crate) fn click_on(&mut self, on: &S::Floor, at: usize, keys: Keys) {
        let Some(Entry { id, what, .. }) = self.alive.entry(at) else { return };
        if !self.can_be_used(at) {
            return;
        }
        let is_heard = match (self.click_of_its_own(at, keys), what.look().does.as_deref(), what) {
            (Some(is_heard), ..) => is_heard,
            (None, Some(Behaviour::Toggle { is_on }), _) => {
                let theirs = *is_on;
                let now = Some(self.shown(on, id, &theirs) != Some(true));
                self.changed(on, id, (&theirs, now));
                self.sends(what, On::Change, Value::Bool(now == Some(true)))
            }
            (None, _, What::Node(node)) => {
                self.keeps_and_shows(on, node);
                self.sends(what, On::Click, Value::None)
            }
            (None, _, What::Part(_)) => self.sends(what, On::Click, Value::None),
        };
        if is_heard {
            self.may_open_under(at);
        }
    }

    /// Sends what an entry has for `on`; whether it has something.
    pub(super) fn sends(&mut self, what: What<'d>, on: On, value: Value) -> bool {
        let Some(action) = what.action(on) else { return false };
        self.stage.send(action, value, Cause::User);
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
    fn a_path_that_nobody_fetches_stays_short_and_spans_the_whole_way() {
        let mut path = Vec::new();
        for at in 0..10_000_u16 {
            goes_to(&mut path, [f32::from(at), 0.0]);
        }
        assert!(path.len() <= 2 * HandAt::PLACES, "{}", path.len());
        assert_eq!((path.first(), path.last()), (Some(&[0.0; 2]), Some(&[9_999.0, 0.0])));
    }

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
