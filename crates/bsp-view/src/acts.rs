//! What becomes of the user's hands in a view: who stands under them ([`Under`]), what a node does
//! then in the app, and what the add-on hears.
//!
//! While a frame is drawn each node that something can happen to says where it stands
//! ([`View::reached`]); what is drawn later lies on top. When all of it is drawn
//! ([`View::finish`]) the hands of the frame go to who was under them. So a click never depends on
//! who was asked first, and works the same whatever paints the view.
//!
//! **What goes on is told as fast as the add-on listens** ([`Flow`]): the middle of a drag waits
//! until the add-on has answered to the one before, and then only the newest is sent. Its start and
//! its end are always sent.

use backspin_contract::packed::Packed;
use backspin_contract::view::{
    Behaviour, Button, Effect, Gesture, Hand, HandAt, Heard as Told, Keys, LiveValue, Node, On,
    Phase, Place as At, State, Value, Walk, answering,
};

use crate::alive::{Entry, What, turned};
use crate::geometry::{Pos, Rect};
use crate::hands::{Act, Did, Done, Event, Hands, Heard, Taker, Whom};
use crate::id::Id;
use crate::stage::{Is, Reach, Stage};
use crate::surface::{Frame, Group};
use crate::turns;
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

    /// The middle of it, where it is seen.
    fn middle(&self) -> Pos {
        self.groups.iter().rev().fold(self.rect.center(), |at, own| own.at(at))
    }
}

/// Who stands under the hand in this frame.
#[derive(Debug, Default)]
pub(crate) struct Under {
    events: Vec<Event>,
    pointer: Option<Pos>,
    /// Who lies on top at the place of each event, and at last at the pointer's; and whether a click
    /// there is a link's in its words.
    tops: Vec<(Option<usize>, bool)>,
    pub places: ByNode<usize, Place>,
    /// Those the keyboard reaches, in the order they are drawn, with the id the painter knows them
    /// by.
    stops: Vec<(usize, Id)>,
    focus: Option<usize>,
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

/// What goes on between a start and an end (module doc).
#[derive(Debug)]
pub(crate) struct Flow {
    who: Id,
    action: Option<u32>,
    /// [`View::answers`] when it was sent last.
    sent_at: u64,
    is_new: bool,
    what: Goes,
}

#[derive(Debug)]
enum Goes {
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
    fn says(&mut self, phase: Phase) -> Value {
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

#[expect(clippy::multiple_inherent_impl, reason = "what the hands do stands in a file of its own")]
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
        is_on.last().copied().unwrap_or_default()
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
        let memory = kept.nodes.entry(id).or_default();
        for (state, is_so) in [
            (State::Hover, can_be_used && is_ours && (is_over || is_dragged)),
            (State::Pressed, can_be_used && (is_pressed || (is_dragged && turns))),
            (State::Dragged, is_dragged && !turns),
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
        self.alive.chain(Some(at)).all(|(_, own)| own.what.look().disabled_because.is_none())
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
    fn walk_of(&self, at: usize) -> Option<(usize, Id, Walk)> {
        let around = self.alive.entry(at)?.around;
        self.alive.chain(around).find_map(|(at, own)| match own.what.look().does.as_deref() {
            Some(Behaviour::Walk { way }) => Some((at, own.id, *way)),
            _ => None,
        })
    }

    fn taker(&self, at: usize, own: Entry<'d>) -> Taker<'d> {
        Taker { at, id: own.id, what: own.what, can_be_used: self.can_be_used(at) }
    }

    /// All of it is drawn: what the hands did goes to who was under them, time goes on, and what is
    /// under way asks for another frame.
    pub fn finish(&mut self, on: &mut S::Floor) {
        if !self.alive.is_on {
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
        let has_typed = self.typed(on);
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

    fn tell(&mut self, (action, value): Told) {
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
    fn hand_at(&self, act: &Act, phase: Phase, grip: u32) -> HandAt {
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
        HandAt { at, part, from, phase, button, keys, grip, ..HandAt::default() }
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
            let middle = self.under.places.get(&at).map(Place::middle).unwrap_or_default();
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

    /// The number, or the place, the entry `at` shows now.
    pub(crate) fn turned_to(&self, on: &S::Floor, at: usize) -> Option<[f64; 2]> {
        let Entry { id, what, .. } = self.alive.entry(at)?;
        let (key, theirs) = turned(what.look())?;
        if let Some(own) = self.alive.kept().lives.place(key, self.alive.world.now) {
            return Some(own);
        }
        Some(crate::state::peek(self, on, id, &theirs))
    }

    /// The hand turns the entry `at`.
    fn turn(&mut self, on: &S::Floor, at: usize, act: &Act, phase: Phase) {
        let Some(own) = self.alive.entry(at) else { return };
        let Some(before) = self.turned_to(on, at) else { return };
        if phase == Phase::Start {
            self.alive.note(at, |own| own.turn_from = before);
        }
        let from = self.alive.kept().nodes.get(&own.id).map_or(before, |own| own.turn_from);
        let to = if phase == Phase::Cancel {
            Some(from)
        } else {
            let place = self.under.places.get(&at);
            place.and_then(|place| {
                let part = place.of(act.at).1;
                let moved = [act.at.x - act.from.x, act.at.y - act.from.y];
                let hand = turns::Hand { part, moved, is_fine: act.keys.shift };
                turns::to(own.what.look().does.as_deref()?, from, &hand)
            })
        };
        let to = to.unwrap_or(before);
        self.turned(on, at, (before, to), matches!(phase, Phase::End | Phase::Cancel));
    }

    /// The user turned the entry `at` from one place to another; `is_over` when they let go.
    fn turned(
        &mut self,
        on: &S::Floor,
        at: usize,
        (before, to): ([f64; 2], [f64; 2]),
        is_over: bool,
    ) {
        let Some(Entry { id, what, .. }) = self.alive.entry(at) else { return };
        let (Some((key, theirs)), Some(does)) = (turned(what.look()), what.look().does.as_deref())
        else {
            return;
        };
        let is_point = matches!(does, Behaviour::Point(_));
        let is_told_at_the_end = match does {
            Behaviour::Range(own) => own.is_told_at_the_end,
            Behaviour::Point(own) => own.is_told_at_the_end,
            Behaviour::Press
            | Behaviour::Toggle { .. }
            | Behaviour::Pick { .. }
            | Behaviour::Walk { .. } => false,
        };
        if before.map(f64::to_bits) != to.map(f64::to_bits) {
            let has_live = self.alive.kept().lives.place(key, 0.0).is_some();
            if has_live {
                let told = self.alive.kept().lives.turned(key, to);
                if let Some(told) = told {
                    self.tell(told);
                }
            } else {
                self.changed(on, id, (&theirs, to));
                self.alive.note(at, |own| own.turned = Some(to));
            }
            let value = if is_point { Value::Point(to) } else { Value::Number(to[0]) };
            let (action, answers) = (what.action(On::Change), self.answers);
            let mut kept = self.alive.kept();
            let is_same = kept.flow.as_ref().is_some_and(|own| own.who == id);
            let sent_at = kept.flow.as_ref().filter(|_| is_same).map(|own| own.sent_at);
            // The first change is told at once.
            let sent_at = sent_at.unwrap_or(answers.wrapping_sub(1));
            let what = Goes::Turn(value);
            kept.flow = Some(Flow { who: id, action, sent_at, is_new: true, what });
        }
        let last = {
            let mut kept = self.alive.kept();
            let is_same = kept.flow.as_ref().is_some_and(|own| own.who == id);
            match &mut kept.flow {
                Some(flow) if is_same && is_over => {
                    let last = flow.is_new.then(|| flow.action.zip(Some(flow.says(Phase::End))));
                    kept.flow = None;
                    last.flatten()
                }
                Some(flow) if is_same && is_told_at_the_end => {
                    // It waits for the end.
                    flow.sent_at = self.answers;
                    None
                }
                _ => None,
            }
        };
        if let Some((action, value)) = last {
            self.stage.send(action, value, false);
        }
    }

    /// The wheel over a number that has the keyboard.
    fn wheel(&mut self, on: &S::Floor, events: &[Event], over: &[Taker<'d>]) {
        let Some(focus) = self.under.focus.filter(|at| over.iter().any(|own| own.at == *at)) else {
            return;
        };
        let look = self.alive.entry(focus).map(|own| own.what.look());
        let Some(does @ Behaviour::Range(_)) = look.and_then(|own| own.does.as_deref()) else {
            return;
        };
        for event in events {
            let Event::Turned([_, down], _, keys) = event else { continue };
            let key = if *down < 0.0 { "ArrowUp" } else { "ArrowDown" };
            let Some(before) = self.turned_to(on, focus) else { continue };
            if let Some(to) = turns::by_key(does, before, key, keys.shift) {
                self.turned(on, focus, (before, to), true);
            }
        }
    }

    /// Values that follow the pointer over what is called so.
    fn point(&mut self, over: &[Taker<'d>], pointer: Option<Pos>) {
        let Some(pointer) = pointer else { return };
        let mut is_new = false;
        for own in over {
            let group = &own.what.look().group;
            if let Some(place) = self.under.places.get(&own.at).filter(|_| !group.is_empty()) {
                is_new |= self.alive.kept().lives.point(group, place.of(pointer).1);
            }
        }
        self.alive.is_moving |= is_new;
    }

    /// The keys of what has the keyboard, from the innermost outwards. Whether one did something.
    fn typed(&mut self, on: &S::Floor) -> bool {
        let chain: Vec<_> = self.alive.chain(self.under.focus).collect();
        let mut has_typed = false;
        for (at, own) in chain {
            if !self.can_be_used(at) {
                continue;
            }
            let look = own.what.look();
            for hand in &look.hands {
                let Gesture::Key(key) = &hand.what else { continue };
                let same = |own: &Gesture| *own == hand.what;
                let takes = |keys: Keys| {
                    let own = answering(&look.hands, same, keys).and_then(|at| look.hands.get(at));
                    own.is_some_and(|own| std::ptr::eq(own, hand))
                };
                let Some(keys) = self.stage.key(on, key, &takes) else { continue };
                has_typed = true;
                self.does(&hand.does);
                if let Some(action) = hand.action {
                    let at = self.under.places.get(&at).map(Place::middle).unwrap_or_default();
                    let (did, button) = (Did::Click, Button::Left);
                    let act = Act { who: own.id, did, at, from: at, button, keys };
                    let hand = self.hand_at(&act, Phase::Whole, 0);
                    self.stage.send(action, Value::Hand(hand), false);
                }
            }
            has_typed |= self.arrows(on, (at, own));
        }
        has_typed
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
                    has_gone |= self.alive.kept().lives.step(&look.group, by);
                }
            }
        }
        has_gone
    }

    /// Whether a value follows the pointer over `group` from one place to the next.
    pub(crate) fn has_stops_over(&self, group: &str) -> bool {
        let root = self.alive.entry(0).map(|own| own.what.look());
        root.is_some_and(|look| {
            look.lives.iter().any(|own| match &own.value {
                LiveValue::Pointer { over, stops } => over == group && !stops.is_empty(),
                _ => false,
            })
        })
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
    fn walks(&mut self) {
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
