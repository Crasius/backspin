//! What of a view changes without the add-on: the states of its nodes, the values that live in the
//! app, and looks on their way.
//!
//! - [`Alive`] is one frame: who stands around whom ([`Entry`]), found once at its start, so that a
//!   node asked for its width out of the middle of a layout still knows its group.
//! - [`Kept`] is what outlives the frame, under the id of the view's root.
//! - [`Eyes`] answers a condition for a node where it stands ([`Around`]).
//!
//! **What moves nobody.** A room is asked for without what the hand does, a paint with it, so a
//! layout never waits for the pointer. The states of the hand are those of the frame before until
//! the node is drawn.
//!
//! **At rest nothing runs**: a frame is asked for only while a value or a look is on its way.
//!
//! **Bound**: one memory per node with a look of its own that was drawn in the last frame.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use backspin_contract::drawing::{Drawing, Part, Shape};
use backspin_contract::view::{
    Around, Behaviour, Cond, Kind, Lives, Look, Node, On, Paint, Point, Range, Reaction, Room,
    State, eased,
};

use crate::geometry::{Pos, Size};
use crate::hands::Hands;
use crate::hands::acts::Flow;
use crate::id::Id;
use crate::kind::item;
use crate::paint::Seen;
use crate::probe::Probe;
use crate::stage::Stage;
use crate::view::{ByNode, View, address, child_id, is_control, root_id, tool_id};

/// What is around a view in this frame, as far as only the painter knows it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[expect(clippy::struct_excessive_bools, reason = "each is a state of its own")]
pub struct World {
    /// In seconds; it only grows.
    pub now: f64,
    /// The room of the place the view stands in, as far as it is seen.
    pub place: Size,
    pub is_light: bool,
    /// The user wants less motion.
    pub is_still: bool,
    /// Another window is in front.
    pub is_behind: bool,
    pub game_runs: bool,
    /// The add-ons are being started again.
    pub is_host_gone: bool,
}

/// A node with something of its own to say, or a part of a drawing.
#[derive(Clone, Copy, Debug)]
pub(crate) enum What<'d> {
    Node(&'d Node),
    Part(&'d Part),
}

impl<'d> What<'d> {
    pub fn look(self) -> &'d Look {
        match self {
            Self::Node(own) => &own.look,
            Self::Part(own) => &own.look,
        }
    }

    pub fn on(self) -> &'d [Reaction] {
        match self {
            Self::Node(own) => &own.on,
            Self::Part(own) => &own.on,
        }
    }

    pub fn action(self, on: On) -> Option<u32> {
        self.on().iter().find(|own| own.on == on).map(|own| own.action)
    }

    fn is_by_itself(self, state: State) -> Option<bool> {
        match self {
            Self::Node(own) => own.is_by_itself(state),
            Self::Part(own) => own.is_by_itself(state),
        }
    }

    /// What its author calls it, where it has a name among others.
    pub fn key(self) -> Option<&'d str> {
        let own = match self {
            Self::Node(own) => &own.key,
            Self::Part(own) => &own.key,
        };
        Some(own.as_str()).filter(|own| !own.is_empty())
    }

    /// Whether the app draws it and does what the hand does to it.
    pub fn is_control(self) -> bool {
        matches!(self, Self::Node(own) if is_control(own) || matches!(own.kind, Kind::Item { .. }))
    }
}

/// Where one of them stands.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry<'d> {
    pub what: What<'d>,
    pub id: Id,
    /// Where its author made it ([`Node::source`]); a part has that of its drawing.
    pub source: &'d str,
    /// The nearest one around it.
    pub around: Option<usize>,
}

/// Which states a node is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct States(u32);

impl States {
    pub const fn has(self, state: State) -> bool {
        self.0 & (1 << state as u32) != 0
    }

    pub const fn put(&mut self, state: State, is_so: bool) {
        let bit = 1 << state as u32;
        self.0 = if is_so { self.0 | bit } else { self.0 & !bit };
    }
}

/// What is remembered of a node.
#[derive(Clone, Debug, Default)]
pub(crate) struct Memory {
    /// The frame it was asked for last, and the one it was drawn in last.
    seen_in: u64,
    drawn_in: u64,
    /// When it came.
    came: f64,
    pub states: States,
    /// Which of them somebody has told ([`Alive::tell`]): what stands on the screen goes before what
    /// the add-on said, which may be older.
    told: States,
    look: Option<Run>,
    fold: Option<Fold>,
    /// What the user turned it to ([`Behaviour::Range`], [`Behaviour::Point`]).
    pub turned: Option<[f64; 2]>,
    /// Where it was when the hand began to turn it.
    pub turn_from: [f64; 2],
    /// Whether it has come into view since it began to say so.
    pub has_come: bool,
    /// Where Tab stops in it ([`Behaviour::Walk`]).
    pub walk_stop: Option<Id>,
    /// Whether what stands over it was there in the last frame, and since when the pointer rests on
    /// it.
    pub was_open: bool,
    pub rests_since: Option<f64>,
}

/// A look on its way.
#[derive(Clone, Debug)]
struct Run {
    /// What it goes to, as the add-on says it: a value that runs in it is no new way.
    to: Paint,
    from: Seen,
    since: f64,
    last: Seen,
}

/// A node that folds away or unfolds.
#[derive(Clone, Copy, Debug)]
struct Fold {
    is_gone: bool,
    from: f32,
    since: f64,
}

/// What of a view outlives a frame.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    frame: u64,
    pub lives: Lives,
    pub nodes: HashMap<Id, Memory>,
    pub hands: Hands,
    pub flow: Option<Flow>,
    /// Who takes the wheel where the pointer is.
    pub wheel: Option<Id>,
    /// Where the pointer rested when the arrows moved a value that follows it: the value is the
    /// keyboard's until the pointer moves.
    pub left_at: Option<Pos>,
}

/// One frame of a view (module doc).
#[derive(Default)]
pub(crate) struct Alive<'d> {
    entries: Vec<Entry<'d>>,
    by_node: ByNode<usize, usize>,
    root: Option<usize>,
    /// All with one name ([`Look::group`]).
    groups: HashMap<&'d str, Vec<usize>>,
    kept: Arc<Mutex<Kept>>,
    pub world: World,
    /// Whether any node has more than what every view has always had. Without it nothing here is
    /// asked. With it the core finds out who a hand and a key are for.
    pub is_on: bool,
    pub is_moving: bool,
    /// Between which times of a player something in this frame looks the same (`hands::players`).
    pub looks: RefCell<Vec<(String, [f64; 2])>>,
    /// The tool that watches the view.
    probe: Option<Rc<Probe>>,
}

/// Beside the id of a node: what is in the hand in place of it.
const IN_HAND: &str = "in the hand";
/// The same for what opens over a node.
pub(crate) const ABOVE: &str = "above";

/// Whether a look says something only this part of the core knows.
fn is_said(look: &Look) -> bool {
    look.paint.is_some()
        || look.room.is_some()
        || !look.when.is_empty()
        || look.appears.is_some()
        || !look.group.is_empty()
        || has_hands(look)
        || look.above.is_some()
        || look.comes_into_view
        || look.drags_as.is_some()
        || look.is_busy
        || look.is_read_only
        || look.invalid_because.is_some()
}

/// Whether its words are values that live in the app.
fn has_live_words(node: &Node) -> bool {
    matches!(&node.kind, Kind::Text { runs, .. } if runs.iter().any(|own| own.says.is_some()))
}

const fn has_hands(look: &Look) -> bool {
    !look.hands.is_empty() || look.does.is_some()
}

impl<'d> Alive<'d> {
    /// Finds who stands around whom in the tree of `root`.
    pub fn of(
        root: &'d Node,
        id: Id,
        kept: Arc<Mutex<Kept>>,
        (world, probe): (World, Option<Rc<Probe>>),
    ) -> Self {
        // Whoever watches a view asks for the states of all of it, and whoever heard the start of a
        // drag hears its end, also when nothing in the view answers a hand any more.
        let is_dragged = kept.lock().is_ok_and(|own| own.hands.dragged().is_some());
        let is_on = !root.look.lives.is_empty() || probe.is_some() || is_dragged;
        let mut own = Self { kept, world, is_on, probe, ..Self::default() };
        own.enter(root, id, None);
        own.root = own.by_node.get(&address(root)).copied();
        if own.is_on {
            let (now, is_still) = (world.now, world.is_still);
            let mut kept = own.kept();
            kept.lives.follow(&root.look.lives, now);
            kept.lives.stands_still(is_still);
        } else {
            own.entries.clear();
            own.groups.clear();
            own.by_node.clear();
            own.root = None;
        }
        own
    }

    fn enter(&mut self, node: &'d Node, id: Id, around: Option<usize>) {
        let look = &node.look;
        let is_said = is_said(look) || has_live_words(node);
        self.is_on |= is_said;
        // Whoever takes a click by itself keeps it from what is around it.
        let is_plain = !node.on.is_empty() || !look.menu.is_empty();
        let takes = is_plain || look.shows.is_some() || look.clip.is_some();
        // What cannot be used takes everything in it along.
        let is_disabled = look.disabled_because.is_some();
        let around = if is_said || takes || is_disabled || is_control(node) {
            let entry = Entry { what: What::Node(node), id, source: &node.source, around };
            Some(self.put(entry, address(node)))
        } else {
            around
        };
        for (at, child) in node.children.iter().enumerate() {
            self.enter(child, child_id((node, id), child, at), around);
        }
        for (at, tool) in node.tools.iter().enumerate() {
            self.enter(tool, tool_id(id, tool, at), around);
        }
        if let Kind::Drawing(Drawing { shapes, .. }) = &node.kind {
            self.parts(shapes, id.with("parts"), (around, &node.source));
        }
        if let Some(above) = &look.above {
            self.enter(&above.node, root_id(id.with(ABOVE), &above.node), around);
        }
        if let Some(own) = &look.drags_as {
            self.enter(own, root_id(id.with(IN_HAND), own), around);
        }
    }

    fn parts(&mut self, shapes: &'d [Shape], id: Id, (around, source): (Option<usize>, &'d str)) {
        for (at, shape) in shapes.iter().enumerate() {
            match shape {
                Shape::Cut { shapes, .. } => self.parts(shapes, id.with(at), (around, source)),
                Shape::Part(part) => {
                    let id = if part.key.is_empty() { id.with(at) } else { id.with(&part.key) };
                    self.is_on = true;
                    let address = std::ptr::from_ref::<Part>(part).addr();
                    let entry = Entry { what: What::Part(part), id, source, around };
                    let around = Some(self.put(entry, address));
                    self.parts(&part.shapes, id, (around, source));
                }
                _ => {}
            }
        }
    }

    fn put(&mut self, entry: Entry<'d>, address: usize) -> usize {
        let at = self.entries.len();
        let look: &'d Look = entry.what.look();
        if !look.group.is_empty() {
            self.groups.entry(&look.group).or_default().push(at);
        }
        self.entries.push(entry);
        self.by_node.insert(address, at);
        at
    }

    pub fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Something of this frame looks the same while the player called `key` is between these two.
    pub fn notes(&self, key: &str, between: [f64; 2]) {
        self.looks.borrow_mut().push((key.to_owned(), between));
    }

    pub fn find(&self, node: &Node) -> Option<usize> {
        if self.is_on { self.by_node.get(&address(node)).copied() } else { None }
    }

    pub fn find_part(&self, part: &Part) -> Option<usize> {
        self.by_node.get(&std::ptr::from_ref(part).addr()).copied()
    }

    /// What is in the hand in place of what a drag carries as `item`.
    pub fn held_as(&self, item: &str) -> Option<(&'d Node, Id)> {
        self.entries.iter().find_map(|own| {
            let look = own.what.look();
            let node = look.drags_as.as_deref().filter(|_| look.drags.as_deref() == Some(item))?;
            Some((node, root_id(own.id.with(IN_HAND), node)))
        })
    }

    pub fn entry(&self, at: usize) -> Option<Entry<'d>> {
        self.entries.get(at).copied()
    }

    /// The entry of the outermost node, where that has something to say itself.
    pub const fn root(&self) -> Option<usize> {
        self.root
    }

    /// The entry that had this id in the frame before.
    pub fn with_id(&self, id: Id) -> Option<usize> {
        self.entries.iter().position(|own| own.id == id)
    }

    /// It and all that stand around it, from it outwards.
    pub fn chain(&self, at: Option<usize>) -> impl Iterator<Item = (usize, Entry<'d>)> + '_ {
        let step = |(_, own): &(usize, Entry<'d>)| {
            let around = own.around?;
            Some((around, self.entry(around)?))
        };
        std::iter::successors(at.and_then(|at| Some((at, self.entry(at)?))), step)
    }

    /// Whether a tool put the entry `at` in `state`. What cannot be used is never under a hand.
    pub fn is_forced(&self, at: usize, state: State) -> bool {
        let Some(forced) = self.probe.as_deref().map(Probe::forced) else { return false };
        let is_so = self.entry(at).is_some_and(|own| forced.has(state, own.what, own.source));
        let needs_use = matches!(state, State::Hover | State::Pressed | State::Dragged);
        is_so && !(needs_use && self.is_disabled(at))
    }

    /// Whether the entry or anything around it says why it cannot be used.
    pub fn is_disabled(&self, at: usize) -> bool {
        self.chain(Some(at)).any(|(_, own)| own.what.look().disabled_because.is_some())
    }

    /// Whether the hand itself has put the entry `at` in `state`, or a tool that stands for one: for
    /// what opens because of it.
    pub fn is_by_hand(&self, at: usize, state: State) -> bool {
        let Some(entry) = self.entry(at) else { return false };
        let forced = self.probe.as_deref().map(Probe::forced);
        if forced.is_some_and(|own| own.has_by_name(state, entry.what)) {
            return true;
        }
        self.kept().nodes.get(&entry.id).is_some_and(|own| own.states.has(state))
    }

    fn eyes<'a>(&'a self, kept: &'a Kept, at: usize, width: f32) -> Eyes<'a, 'd> {
        Eyes { alive: self, kept, at, width }
    }

    /// The room `at` asks for where `width` is given to what it stands in. `None` when it says
    /// nothing.
    pub fn room(&self, at: usize, width: f32) -> Option<Room> {
        let look = self.entry(at)?.what.look();
        let says = look.room.is_some() || look.when.iter().any(|own| own.room != Room::default());
        says.then(|| look.now(&self.eyes(&self.kept(), at, width), false).1)
    }

    /// How much of a node is there, from 0 for one that is gone to 1; in between it folds.
    pub fn presence(&mut self, at: usize, is_gone: bool) -> f32 {
        let target = if is_gone { 0.0 } else { 1.0 };
        let Some(entry) = self.entry(at) else { return target };
        let Some(ease) = entry.what.look().ease.filter(|_| !self.world.is_still) else {
            return target;
        };
        let now = self.world.now;
        let mut kept = self.kept();
        let frame = kept.frame;
        let memory = kept.nodes.entry(entry.id).or_default();
        memory.seen_in = frame;
        let fold = memory.fold.get_or_insert(Fold { is_gone, from: target, since: f64::MIN });
        let share = |fold: &Fold, to: f32| {
            let (part, is_moving) = eased(ease, now - fold.since);
            (if is_moving { fold.from + (to - fold.from) * part } else { to }, is_moving)
        };
        if fold.is_gone != is_gone {
            let was = share(fold, 1.0 - target).0;
            *fold = Fold { is_gone, from: was, since: now };
        }
        let (part, is_moving) = share(fold, target);
        drop(kept);
        self.is_moving |= is_moving;
        // It may go a little beyond its end; a room cannot.
        part.clamp(0.0, 1.0)
    }

    /// What `look` asks of the eyes of `at`.
    pub fn ask<R>(&self, at: usize, width: f32, ask: impl FnOnce(&dyn Around) -> R) -> R {
        ask(&self.eyes(&self.kept(), at, width))
    }

    /// The paint of `at` in this frame; `find` makes one that is seen of what the add-on says. The
    /// second one is where the pointer finds it: without what the hand does to it.
    pub fn paint(
        &mut self,
        (at, width): (usize, f32),
        find: impl Fn(&Paint, &dyn Around) -> Seen,
    ) -> (Seen, Option<Seen>) {
        let Some(entry) = self.entry(at) else { return Default::default() };
        let look = entry.what.look();
        let now = self.world.now;
        let mut kept = self.kept();
        let eyes = self.eyes(&kept, at, width);
        let (said, _) = look.now(&eyes, true);
        let target = find(&said, &eyes);
        let is_of_the_hand = look.when.iter().any(|own| own.on.is_of_the_hand());
        let rests = is_of_the_hand.then(|| find(&look.now(&eyes, false).0, &eyes));
        let appears = look.appears.as_deref().filter(|_| !self.world.is_still);
        let begins = appears.map(|own| {
            let mut paint = said.clone();
            paint.lay(own.from.clone());
            (find(&paint, &eyes), own.ease, f64::from(own.after_ms) / 1000.0)
        });
        let frame = kept.frame;
        let memory = kept.nodes.entry(entry.id).or_default();
        // One that was not there in the frame before is new, and where it comes from is its own
        // look unless it says how it appears.
        if memory.drawn_in == 0 || memory.drawn_in + 1 < frame {
            (memory.came, memory.look) = (now, None);
        }
        (memory.seen_in, memory.drawn_in) = (frame, frame);
        let mut is_moving = false;
        let mut seen = target;
        if let Some(ease) = look.ease.filter(|_| !self.world.is_still) {
            let run = memory.look.get_or_insert_with(|| Run {
                to: said.clone(),
                from: seen.clone(),
                since: f64::MIN,
                last: seen.clone(),
            });
            if run.to != said {
                *run = Run { to: said, from: run.last.clone(), since: now, last: run.last.clone() };
            }
            let (part, is_under_way) = eased(ease, now - run.since);
            if is_under_way {
                seen = run.from.toward(&seen, part);
            }
            run.last.clone_from(&seen);
            is_moving |= is_under_way;
        }
        if let Some((from, ease, after)) = begins {
            let (part, is_under_way) = eased(ease, (now - memory.came - after).max(0.0));
            if is_under_way {
                seen = from.toward(&seen, part);
            }
            is_moving |= is_under_way;
        }
        drop(kept);
        self.is_moving |= is_moving;
        (seen, rests)
    }

    /// Remembers something of `at`, which is drawn in this frame.
    pub fn note(&self, at: usize, note: impl FnOnce(&mut Memory)) {
        let Some(entry) = self.entry(at) else { return };
        let mut kept = self.kept();
        let frame = kept.frame;
        let memory = kept.nodes.entry(entry.id).or_default();
        memory.seen_in = frame;
        note(memory);
    }

    /// The entry `at` is in `state` or not, as it stands on the screen now. A look that waits for it
    /// has it with the next frame.
    pub fn tell(&mut self, at: usize, state: State, is_so: bool) {
        let mut has_changed = false;
        self.note(at, |own| {
            has_changed = own.states.has(state) != is_so || !own.told.has(state);
            own.states.put(state, is_so);
            own.told.put(state, true);
        });
        self.is_moving |= has_changed;
    }

    /// The frame is drawn: what was not in it is forgotten.
    pub fn end(&self) {
        let mut kept = self.kept();
        let frame = kept.frame;
        kept.nodes.retain(|_, own| own.seen_in == frame);
        kept.frame += 1;
    }

    /// Before the first frame anything is drawn in.
    pub fn begin(&self) {
        let mut kept = self.kept();
        kept.frame = kept.frame.max(1);
    }
}

/// A node where it stands, asked by a condition.
struct Eyes<'a, 'd> {
    alive: &'a Alive<'d>,
    kept: &'a Kept,
    at: usize,
    width: f32,
}

/// The least time of a clip after which something in a view is drawn anew, in seconds (our own number): a
/// picture of a clip of sixty a second.
const PICTURE: f64 = 1.0 / 60.0;
/// How long after its time a change is drawn, so that whoever asks then finds it.
const AFTER: f64 = 0.001;

impl<'d> Eyes<'_, 'd> {
    /// What the user turns with the node or the nearest one around it: its id, the name of the value and
    /// where that is by itself.
    fn turns(&self) -> Option<(Id, &'d str, [f64; 2])> {
        let mut chain = self.alive.chain(Some(self.at));
        chain.find_map(|(_, own)| {
            let (key, at) = turned(own.what.look())?;
            Some((own.id, key, at))
        })
    }
}

impl Around for Eyes<'_, '_> {
    fn is(&self, state: State) -> bool {
        let Some(entry) = self.alive.entry(self.at) else { return false };
        if self.alive.is_forced(self.at, state) {
            return true;
        }
        let memory = self.kept.nodes.get(&entry.id);
        if let Some(own) = memory.filter(|own| own.told.has(state)) {
            return own.states.has(state);
        }
        if let Some(is_so) = entry.what.is_by_itself(state) {
            return is_so;
        }
        let world = &self.alive.world;
        match state {
            State::Light => world.is_light,
            State::Dark => !world.is_light,
            State::LessMotion => world.is_still,
            State::WindowBehind => world.is_behind,
            State::GameRuns => world.game_runs,
            State::HostGone => world.is_host_gone,
            State::Open => entry.what.look().above.as_deref().is_some_and(|own| {
                let flag = self.kept.lives.number(&own.flag, world.now);
                flag.is_some_and(|now| now > 0.0)
            }),
            _ => memory.is_some_and(|own| own.states.has(state)),
        }
    }

    fn live(&self, key: &str) -> Option<[f32; 2]> {
        if !key.is_empty() {
            return self.kept.lives.get(key, self.alive.world.now);
        }
        let (id, key, at) = self.turns()?;
        if !key.is_empty() {
            return self.live(key);
        }
        let now = self.kept.nodes.get(&id).and_then(|own| own.turned).unwrap_or(at);
        #[expect(clippy::cast_possible_truncation, reason = "a look is drawn with these")]
        let now = now.map(|own| own as f32);
        Some(now)
    }

    fn looks_the_same(&self, key: &str, [from, to]: [f32; 2]) {
        let key = if key.is_empty() { self.turns().map_or(key, |(_, key, _)| key) } else { key };
        let Some((_, player)) = self.kept.lives.player(key, self.alive.world.now) else { return };
        let from = f64::from(from).min(player.at - PICTURE) - AFTER;
        let to = f64::from(to).max(player.at + PICTURE) + AFTER;
        self.alive.notes(key, [from, to]);
    }

    fn room(&self) -> [f32; 2] {
        [self.width, self.alive.world.place.y]
    }

    fn within(&self, name: &str, cond: &Cond) -> Option<bool> {
        let around = self.alive.entry(self.at)?.around;
        let mut chain = self.alive.chain(around);
        let (at, _) = chain.find(|(_, own)| own.what.look().group == name)?;
        cond.holds(&Self { at, ..*self })
    }

    fn anywhere(&self, name: &str, cond: &Cond) -> Option<bool> {
        let all = self.alive.groups.get(name)?;
        let mut answers = all.iter().filter_map(|at| cond.holds(&Self { at: *at, ..*self }));
        Some(answers.any(|own| own))
    }
}

/// The value a look turns, by its name and as it says it.
pub(crate) fn turned(look: &Look) -> Option<(&str, [f64; 2])> {
    match look.does.as_deref()? {
        Behaviour::Range(Range { live, at, .. }) => Some((live, [*at, 0.0])),
        Behaviour::Point(Point { live, at, .. }) => Some((live, *at)),
        Behaviour::Press
        | Behaviour::Toggle { .. }
        | Behaviour::Pick { .. }
        | Behaviour::Walk { .. } => None,
    }
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "what lives in a view stands in a file of its own"
)]
impl<'d, S: Stage<'d>> View<'d, S> {
    /// Begins a frame of the tree of `node`, which has `width` points. Before anything is asked of
    /// it: a view that is only measured begins as well.
    pub fn begin(&mut self, on: &S::Floor, node: &'d Node, id: Id, width: f32) {
        // A tree whose first line is the whole view has nobody around it to say so.
        self.has_carets = item::folds(node);
        let own = id.with("alive");
        let world = self.stage.world(on);
        let probe = self.probe.clone();
        let world = probe.as_ref().map_or(world, |own| own.forced().around(world));
        // Most views have nothing that is alive, and then none of this is kept.
        let before = self.stage.recall::<Arc<Mutex<Kept>>>(on, own);
        let is_new = before.is_none();
        self.alive = Alive::of(node, id, before.unwrap_or_default(), (world, probe));
        if self.alive.is_on {
            self.alive.begin();
            if is_new {
                let kept = Arc::clone(&self.alive.kept);
                self.stage.keep(on, own, Some(kept));
            }
            self.steers();
            self.finds_players();
        } else if !is_new {
            self.stage.keep::<Arc<Mutex<Kept>>>(on, own, None);
        }
        self.given.width = width;
        self.look_ahead(on, node, id);
    }

    /// The room `node` asks for, `None` when it says nothing about it.
    pub(crate) fn room(&mut self, node: &Node) -> Option<Rc<Room>> {
        let at = self.alive.find(node)?;
        let key = (address(node), self.given.width.to_bits());
        if let Some(room) = self.rooms.get(&key) {
            return room.clone();
        }
        let room = self.alive.room(at, self.given.width).map(Rc::new);
        self.rooms.insert(key, room.clone());
        room
    }
}
