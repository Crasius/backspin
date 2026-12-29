//! One view in one frame: how large a node is, and who gets the room.
//!
//! Three questions, asked from the leaves up: [`View::wide`] (as wide as it likes to be),
//! [`View::least`] (as narrow as it can still be read) and [`View::high`] (at a width).
//! [`View::draw`] then hands out rects from the root down.
//!
//! - **Across.** A row gives each child the width it likes. What is left over goes to those that
//!   grow, by their share; when it is too narrow, each gives way in proportion down to its least
//!   width. Those that grow start from nothing, so two of them side by side are equally wide.
//!   A row that is too narrow even for that goes on in the next line, unless it stands in columns
//!   (`kind::table`).
//! - **Down.** Children are as high as they are. In a room of a fixed height those that grow take
//!   what is left, and those that scroll give way ([`gives_way`]).
//! - **On one baseline** ([`Align::Baseline`]) a row is a line of words: it never goes on, and what
//!   has no room is cut from its end.
//! - In a column, blocks (a text, a card, a list) are as wide as it, and controls as wide as they
//!   like, unless it stretches them.
//! - Settings that follow each other are one card of rows, as on the app's own settings pages.
//!
//! What an add-on says about a node's room comes from one place, [`View::own`], whichever of the
//! words of the contract it used.
//!
//! [`Align::Baseline`]: backspin_contract::view::Align::Baseline

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasherDefault;
use std::rc::Rc;

use backspin_contract::view::{Align, Kind, Letters, Node, On, Room, State, Value};

use crate::acts::Under;
use crate::alive::Alive;
use crate::geometry::{Inset, Rect};
use crate::id::{Id, Mix};
use crate::kind::{Gives, Here, Owner, Stands, Widget, column, nature, table, widget};
use crate::paint::{Ground, Seen};
use crate::stage::{Color, Dropping, Paint, Reach, Round, Stage};
use crate::surface::{Group, Rgba};
use crate::{look, state};

pub(crate) type ByNode<K, V> = HashMap<K, V, BuildHasherDefault<Mix>>;

/// One view while it is laid out and drawn (module doc), and what its nodes leave for each other.
/// `'d` is the tree's.
///
/// **Bound**: a width, a least width and its heights per node of the tree, for one frame.
pub struct View<'d, S> {
    pub stage: S,
    /// How often the add-on has answered: tells an echo of a change from a refusal
    /// ([`crate::state`]).
    pub answers: u64,
    /// Whether the texts being drawn stand in the middle.
    pub is_centred: bool,
    /// Whether the tree being drawn has lines to fold, which keep room for a caret.
    pub has_carets: bool,
    /// The answers of this frame, by the node's address and the room it stands in: a row inside a
    /// row asks for them again.
    pub(crate) widths: ByNode<(usize, u32), f32>,
    pub(crate) heights: ByNode<(usize, u32, u32), f32>,
    pub(crate) rooms: ByNode<(usize, u32), Option<Rc<Room>>>,
    /// The widths, least widths and shares the parts of rows have from their columns, and those
    /// rows.
    pub(crate) columns: ByNode<usize, (f32, f32)>,
    pub(crate) shares: ByNode<usize, f32>,
    pub(crate) lined: HashSet<usize, BuildHasherDefault<Mix>>,
    pub(crate) alive: Alive<'d>,
    pub(crate) under: Under,
    /// What is done to all around the node being drawn, from the outermost, as the pointer finds it.
    pub(crate) groups: Vec<Group>,
    pub(crate) given: Given,
    /// In so many seconds something is due.
    pub(crate) due: Option<f64>,
}

/// What a node hands down to what stands in it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Given {
    /// The room a condition asks for ([`backspin_contract::view::Cond::Wide`]).
    pub width: f32,
    pub set: Letters,
    pub ink: Option<Rgba>,
}

/// A length an add-on names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Long {
    Points(f32),
    /// Of the room it is given.
    Share(f32),
}

impl Long {
    /// In points, where `room` is there for it.
    pub fn of(self, room: f32) -> f32 {
        match self {
            Self::Points(own) => own,
            Self::Share(own) => (own * room).max(0.0),
        }
    }
}

/// What a node asks of the layout.
#[derive(Clone, Debug)]
pub(crate) struct Own {
    pub width: Option<Long>,
    pub height: Option<Long>,
    pub least: [f32; 2],
    pub most: [f32; 2],
    /// Its width by its height.
    pub ratio: Option<f32>,
    pub grow: f32,
    pub pad: Inset,
    /// Between its children, beside and below each other.
    pub gap: [f32; 2],
    /// Whether it names the gap itself.
    pub is_gap_said: bool,
    /// How much of it is there: less than 1 while it folds.
    pub presence: f32,
    /// What else it says.
    pub room: Option<Rc<Room>>,
}

impl Own {
    /// `width` within its ends.
    pub fn clamped(&self, width: f32) -> f32 {
        width.min(self.most[0]).max(self.least[0])
    }

    fn high(&self, height: f32) -> f32 {
        height.min(self.most[1]).max(self.least[1])
    }

    /// The width it has whatever stands in it.
    pub fn fixed(&self) -> Option<f32> {
        let of_height = || match (self.ratio, self.height) {
            (Some(ratio), Some(Long::Points(height))) => Some(height * ratio),
            _ => None,
        };
        match self.width {
            Some(Long::Points(own)) => Some(self.clamped(own)),
            _ => of_height().map(|own| self.clamped(own)),
        }
    }
}

/// The children that take room, each with its id.
pub fn children(node: &Node, id: Id) -> impl DoubleEndedIterator<Item = (&Node, Id)> {
    let all = node.children.iter().enumerate();
    all.filter(|(_, child)| !matches!(child.kind, Kind::Nothing))
        .map(move |(index, child)| (child, child_id(child, id, index)))
}

/// Where the state of the child at `index` hangs: on its key, or on its place.
pub fn child_id(child: &Node, id: Id, index: usize) -> Id {
    if child.key.is_empty() { id.with(index) } else { id.with(&child.key) }
}

#[expect(clippy::cast_precision_loss, reason = "a view's children")]
pub(crate) fn gaps(count: usize, gap: f32) -> f32 {
    count.saturating_sub(1) as f32 * gap
}

/// How much of the gap before each part is there while some of them fold: none before the first
/// that is there, and all of them together one less than there are parts.
pub(crate) fn before_each(there: impl IntoIterator<Item = f32>) -> Vec<f32> {
    let mut sum = 0.0_f32;
    let one = |own: f32| {
        let before = (sum - 1.0).max(0.0);
        sum += own;
        (sum - 1.0).max(0.0) - before
    };
    there.into_iter().map(one).collect()
}

pub(crate) fn address(node: &Node) -> usize {
    std::ptr::from_ref(node).addr()
}

/// Whether `node` scrolls in a room that is lower than it, so that it can fill one.
pub fn gives_way(node: &Node) -> bool {
    let has_height = node.look.room.as_deref().is_some_and(|own| own.height.is_some());
    node.look.height.is_none()
        && !has_height
        && match nature(node).gives {
            Gives::Way => true,
            Gives::WithParts => node.children.iter().any(gives_way),
        }
}

/// Whether a node is one of the app's controls, which stands as it is in a line of words, a
/// settings row and a layout alike.
pub fn is_control(node: &Node) -> bool {
    matches!(nature(node).stands, Stands::Control)
}

/// Whether a click on a node does something.
pub fn takes_click(node: &Node) -> bool {
    node.action(On::Click).is_some() || node.look.shows.is_some()
}

/// Whether one or two clicks on it do.
pub(crate) fn is_clickable(node: &Node) -> bool {
    takes_click(node) || node.action(On::Open).is_some()
}

/// Between the children of `node`; a column without a gap of its own sets some parts closer and
/// some wider apart (`kind::column`).
pub fn gap(node: &Node) -> f32 {
    node.look.gap.map_or_else(|| nature(node).gap, look::space)
}

#[expect(clippy::multiple_inherent_impl, reason = "how large a node is and who gets the room")]
impl<'d, S: Stage<'d>> View<'d, S> {
    pub fn new(stage: S, answers: u64) -> Self {
        Self {
            stage,
            answers,
            is_centred: false,
            has_carets: false,
            widths: ByNode::default(),
            heights: ByNode::default(),
            rooms: ByNode::default(),
            columns: ByNode::default(),
            shares: ByNode::default(),
            lined: HashSet::default(),
            alive: Alive::default(),
            under: Under::default(),
            groups: Vec::new(),
            given: Given::default(),
            due: None,
        }
    }

    /// Before a frame is drawn, after [`Self::begin`]: what the hands did since the last one.
    pub fn hear(&mut self, on: &S::Floor) {
        if self.alive.is_on {
            self.listen(on);
        }
    }

    /// What tells the answers for a node apart that depend on the room around it.
    fn key(&self, node: &Node) -> (usize, u32) {
        let width = if self.alive.is_on { self.given.width.to_bits() } else { 0 };
        (address(node), width)
    }

    /// What `node` asks of the layout.
    pub(crate) fn own(&mut self, node: &Node) -> Own {
        let look = &node.look;
        let nature = nature(node);
        let room = self.room(node);
        let said = room.as_deref();
        let long = |own: Option<&backspin_contract::view::Length>| {
            own.map(|own| {
                let at = self.alive.find(node);
                let to = at.map_or(own.to.at, |at| {
                    self.alive.ask(at, self.given.width, |eyes| own.to.now(eyes))
                });
                let to = if to.is_finite() { to.max(0.0) } else { 0.0 };
                if own.is_share { Long::Share(to) } else { Long::Points(to) }
            })
        };
        let width = long(said.and_then(|own| own.width.as_ref()));
        let height = long(said.and_then(|own| own.height.as_ref()));
        let width = width.or(look.width.map(Long::Points));
        let height = height.or(look.height.map(Long::Points));
        let pad = said.and_then(|own| own.pad.as_ref()).map(Inset::of);
        let pad = pad.unwrap_or_else(|| Inset::all(look.pad.map_or(nature.pad, look::space)));
        let gap = said.and_then(|own| own.gap);
        let usual = look.gap.map_or(nature.gap, look::space);
        let share = self.shares.get(&address(node)).copied();
        let grow = share.or(said.and_then(|own| own.grow)).unwrap_or(look.grow);
        let is_gone = said.and_then(|own| own.is_gone).unwrap_or_default();
        let has_fold = said.is_some_and(|own| own.is_gone.is_some())
            || look.when.iter().any(|own| own.room.is_gone.is_some());
        let presence = match self.alive.find(node) {
            Some(at) if has_fold => self.alive.presence(at, is_gone),
            _ => 1.0,
        };
        let size = |own: Option<f32>, rest: f32| own.filter(|own| own.is_finite()).unwrap_or(rest);
        Own {
            width,
            height,
            least: [
                size(said.and_then(|own| own.least_width), 0.0),
                size(said.and_then(|own| own.least_height), 0.0),
            ],
            most: [
                size(said.and_then(|own| own.most_width).or(look.max_width), f32::INFINITY),
                size(said.and_then(|own| own.most_height), f32::INFINITY),
            ],
            ratio: said.and_then(|own| own.ratio).filter(|own| own.is_finite() && *own > 0.0),
            // A spacer grows by itself.
            grow: if matches!(node.kind, Kind::Spacer) { grow.max(1.0) } else { grow },
            pad,
            gap: gap.map_or([usual; 2], |own| own.map(look::dist)),
            is_gap_said: gap.is_some() || look.gap.is_some(),
            presence,
            room,
        }
    }

    /// The width and the height `node` names in points.
    pub(crate) fn sides(&mut self, node: &Node) -> [Option<f32>; 2] {
        let own = self.own(node);
        [own.width, own.height].map(|own| match own {
            Some(Long::Points(own)) => Some(own),
            _ => None,
        })
    }

    /// Where `node` stands in the stack it is in, in shares of the room it leaves; `None` for one
    /// that says nothing about it.
    pub(crate) fn stands_at(&mut self, node: &'d Node) -> Option<[f32; 2]> {
        let at = self.alive.find(node)?;
        let look = &node.look;
        let says = |own: &backspin_contract::view::Paint| own.at.is_some();
        let is_said = look.paint.as_deref().is_some_and(says)
            || look.when.iter().any(|own| says(&own.paint))
            || look.appears.as_deref().is_some_and(|own| says(&own.from));
        if is_said { self.paint_of(at).0.at } else { None }
    }

    /// Does `then` in a room of its own, `width` wide: what stands in it is asked how it looks there.
    pub(crate) fn in_room<R>(&mut self, width: f32, then: impl FnOnce(&mut Self) -> R) -> R {
        let before = std::mem::replace(&mut self.given.width, width);
        let own = then(self);
        self.given.width = before;
        own
    }

    /// The width `node` names in points.
    pub(crate) fn said_width(&mut self, node: &Node) -> f32 {
        self.own(node).fixed().unwrap_or_default()
    }

    /// Its share of the room left over.
    pub(crate) fn grows(&mut self, node: &Node) -> f32 {
        self.own(node).grow
    }

    /// Whether a node is as wide as the column it stands in; a control is as wide as it likes, and
    /// so is what has a size of its own.
    pub(crate) fn is_block(&mut self, node: &Node) -> bool {
        nature(node).is_block || self.grows(node) > 0.0
    }

    /// The children of `node` that take room, each with its id. One that is on its way out is still
    /// among them.
    pub(crate) fn children(&mut self, node: &'d Node, id: Id) -> Vec<(&'d Node, Id)> {
        let mut all: Vec<_> = children(node, id).collect();
        if self.alive.is_on {
            all.retain(|(child, _)| self.own(child).presence > 0.0);
        }
        all
    }

    /// Hands down what a node gives what stands in it: letters, and its width where it has one of
    /// its own. What was before comes back.
    fn give(&mut self, own: &Own, width: Option<f32>) -> Given {
        let before = self.given;
        if let Some(letters) = own.room.as_deref().and_then(|own| own.letters) {
            self.given.set.lay(letters);
        }
        if own.width.is_some()
            && let Some(width) = width
        {
            self.given.width = (width - own.pad.across()).max(0.0);
        }
        before
    }

    /// The width `node` likes.
    pub fn wide(&mut self, on: &S::Floor, node: &'d Node, id: Id) -> f32 {
        let column = self.columns.get(&address(node)).map(|(width, _)| width);
        if let Some(width) = column.or_else(|| self.widths.get(&self.key(node))) {
            return *width;
        }
        let own = self.own(node);
        if let Some(width) = own.fixed() {
            return width;
        }
        table::line_up(self, on, node, id);
        let before = self.give(&own, None);
        let wide = widget!(node, widget => widget.wide(self, on, (node, id), false));
        self.given = before;
        let wide = own.clamped((wide + own.pad.across()).ceil());
        self.widths.insert(self.key(node), wide);
        wide
    }

    /// [`Self::wide`] without rounding, for words and controls that stand in a line of words or of
    /// pills: what follows one starts where it ends.
    pub fn exactly_wide(&mut self, on: &S::Floor, node: &'d Node, id: Id) -> f32 {
        if !nature(node).is_exact || self.columns.contains_key(&address(node)) {
            return self.wide(on, node, id);
        }
        let own = self.own(node);
        let is_plain = own.width.is_none() && own.most[0].is_infinite() && own.least[0] <= 0.0;
        if is_plain && own.pad == Inset::default() {
            let before = self.give(&own, None);
            let wide = widget!(node, widget => widget.wide(self, on, (node, id), true));
            self.given = before;
            return wide;
        }
        self.wide(on, node, id)
    }

    /// The least width at which `node` can still be read.
    pub fn least(&mut self, on: &S::Floor, node: &'d Node, id: Id) -> f32 {
        if let Some((_, least)) = self.columns.get(&address(node)) {
            return *least;
        }
        let own = self.own(node);
        if let Some(width) = own.fixed() {
            return width;
        }
        table::line_up(self, on, node, id);
        let before = self.give(&own, None);
        let least = widget!(node, widget => widget.least(self, on, (node, id)));
        self.given = before;
        own.clamped(least)
    }

    /// The height of `node` at `width`.
    pub fn high(&mut self, on: &S::Floor, node: &'d Node, id: Id, width: f32) -> f32 {
        let own = self.own(node);
        // A wrap's is the one of its first line.
        if let Some(Long::Points(height)) = own.height
            && !matches!(node.kind, Kind::Wrap)
        {
            return own.high(height);
        }
        let width = own.clamped(width);
        if let Some(ratio) = own.ratio {
            return own.high((width / ratio).ceil());
        }
        let (address, room) = self.key(node);
        let key = (address, room, width.to_bits());
        if let Some(height) = self.heights.get(&key) {
            return *height;
        }
        table::line_up(self, on, node, id);
        let inner = (width - own.pad.across()).max(0.0);
        let before = self.give(&own, Some(width));
        let high = widget!(node, widget => widget.high(self, on, (node, id), inner));
        self.given = before;
        let high = own.high((high + own.pad.down()).ceil());
        self.heights.insert(key, high);
        high
    }

    /// Draws `node` in `rect`, which [`Self::wide`] and [`Self::high`] gave it.
    pub fn draw(&mut self, on: &mut S::Floor, node: &'d Node, id: Id, rect: Rect) {
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        if node.action(On::Arrive).is_some()
            && let Some(is_new) = self.stage.came(on, id)
        {
            self.act(node, On::Arrive, Value::Bool(is_new));
        }
        table::line_up(self, on, node, id);
        let own = self.own(node);
        let before = self.give(&own, Some(rect.width()));
        if let Some(at) = self.alive.find(node) {
            self.lively(on, (node, id, at), rect, own.pad);
        } else {
            S::inside(self, on, node, id, rect, |view, on| {
                let here = view.stand(on, (node, id), (rect, own.pad), None);
                widget!(node, widget => widget.draw(view, on, here));
            });
        }
        self.given = before;
    }

    /// Draws a node that has an entry of its own: what it does with the hand on it comes first, for
    /// that decides how it looks.
    fn lively(
        &mut self,
        on: &mut S::Floor,
        (node, id, at): (&'d Node, Id, usize),
        rect: Rect,
        pad: Inset,
    ) {
        let is_over = self.reached(on, at, (rect, None), |_| true);
        let surface = (!is_answering(node)).then(|| id.with("surface"));
        self.feel(on, at, surface, is_over);
        if let Some(now) = self.turned_to(on, at) {
            self.alive.note(at, |own| own.turned = Some(now));
        }
        let (seen, rests) = self.paint_of(at);
        if is_over && let Some(cursor) = seen.cursor {
            self.stage.cursor(on, cursor);
        }
        let mut group = seen.group(rect);
        if seen.is_hidden {
            // The keyboard reaches one that it would show, so that one is there without being seen.
            if !node.look.can_be_revealed() {
                return;
            }
            group.opacity = 0.0;
            if self.is(at, State::FocusWithin) {
                group.opacity = 1.0;
            }
        }
        self.given.ink = seen.ink.or(self.given.ink);
        let look = (has_look(&seen)).then_some(seen);
        let draw = |view: &mut Self, on: &mut S::Floor| {
            S::inside(view, on, node, id, rect, |view, on| {
                let here = view.stand(on, (node, id), (rect, pad), look);
                widget!(node, widget => widget.draw(view, on, here));
            });
        };
        if group.is_none() {
            draw(self, on);
        } else {
            let still = rests.map_or(group, |own| Group { opacity: 1.0, ..own.group(rect) });
            self.groups.push(still);
            S::group(self, on, &group, draw);
            self.groups.pop();
        }
        self.comes(on, at, rect);
        self.above(on, at, rect);
    }

    /// Scrolls to a node that has just begun to ask for it.
    fn comes(&mut self, on: &mut S::Floor, at: usize, rect: Rect) {
        let asks = self.alive.entry(at).is_some_and(|own| own.what.look().comes_into_view);
        let mut has_come = false;
        self.alive.note(at, |own| has_come = std::mem::replace(&mut own.has_come, asks));
        if asks && !has_come {
            self.stage.scroll_to(on, self.seen_at(rect));
        }
    }

    /// Where the parts of a node stand, once what lies under it is drawn.
    fn stand(
        &mut self,
        on: &mut S::Floor,
        (node, id): (&'d Node, Id),
        (rect, pad): (Rect, Inset),
        seen: Option<Seen>,
    ) -> Here<'d> {
        let stands = nature(node).stands;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a byte of them"
        )]
        let corners = seen.as_ref().and_then(|own| own.corners).map(|own| {
            let rect = rect.inset(pad);
            crate::outline::fitting(own, rect).map(|own| own.min(255.0) as u8)
        });
        match stands {
            Stands::Control | Stands::Line => Here { node, id, rect, owner: None, corners },
            Stands::Plate | Stands::Bare | Stands::Card => {
                let owner = self.surface(on, (node, id), rect, stands, seen);
                Here { node, id, rect: rect.inset(pad), owner, corners }
            }
        }
    }

    /// What lies under a node that is no control: a card's surface, and the plate of what can be
    /// clicked; who it is when the user can click it.
    fn surface(
        &mut self,
        on: &mut S::Floor,
        (node, id): (&'d Node, Id),
        rect: Rect,
        stands: Stands,
        seen: Option<Seen>,
    ) -> Option<Owner> {
        let is_selected = node.look.is_selected || self.is_on_wall(node);
        let own_id = id.with("surface");
        let at = self.alive.find(node);
        let reach = Reach::of(node, own_id, self.seen_at(rect), is_selected);
        let reach = reach.map(|reach| match at {
            Some(at) if self.alive.has_hands => self.reach(on, at, reach),
            _ => reach,
        });
        let is_clickable = reach.as_ref().is_some_and(|own| own.is_clickable);
        let owner = reach.map(|reach| {
            let touch = self.stage.touch(on, &reach);
            for (state, is_so) in [
                (State::Dragged, touch.is_carried),
                (State::CanDrop, touch.dropping != Dropping::None),
                (State::DropOver, touch.dropping == Dropping::Over),
                (State::DropRefused, touch.dropping == Dropping::Refused),
            ] {
                // A drag of its own hands is noted before it is drawn.
                if state != State::Dragged || node.look.drags.is_some() {
                    self.is_in(node, state, is_so);
                }
            }
            match at {
                // Who a pointer is for is found when all of the view is drawn.
                Some(at) if self.alive.has_hands => {
                    if let Some(keys) = touch.by_key {
                        self.click_on(on, at, keys);
                    }
                }
                _ if touch.is_double_clicked && node.action(On::Open).is_some() => {
                    self.act(node, On::Open, Value::None);
                }
                _ => {
                    if touch.is_clicked && takes_click(node) && self.clicked(on, node) {
                        self.stage.opens_under(own_id, rect);
                    }
                }
            }
            Owner { id: own_id, is_hovered: touch.is_hovered }
        });
        let owner = owner.filter(|_| is_clickable);
        let is_card = matches!(stands, Stands::Card);
        let is_bare = matches!(stands, Stands::Bare);
        let round = if is_card { Round::Medium } else { Round::Control };
        let fill = match (is_card, is_selected && !is_bare) {
            (true, _) => Color::Panel,
            (false, true) => Color::Raise,
            (false, false) => Color::Clear,
        };
        let edge = if is_selected { (look::RING, Color::Inverse) } else { (1.0, Color::Line) };
        let edge = is_card.then_some(edge);
        let of = owner.filter(|_| !is_bare).map(|owner| owner.id);
        let Some(seen) = seen else {
            if of.is_some() || fill != Color::Clear || edge.is_some() {
                self.stage.paint(on, Paint::Plate { rect, round, fill, of, edge });
            }
            return owner;
        };
        let ground = Ground {
            fill: (fill != Color::Clear).then(|| self.stage.tint(fill)),
            edge: edge.map(|(width, own)| ([width; 4], self.stage.tint(own))),
            corners: [round.radius(); 4],
        };
        let corners = seen.corners.unwrap_or(ground.corners);
        let surface = seen.surface(rect, &ground);
        self.stage.paint(on, Paint::Surface(&surface));
        // A node that says itself how it looks under the hand is left at that.
        let says = node.look.when.iter().any(|own| own.on.is_of_the_hand());
        let is_felt = of.is_some() && !says;
        if let Some(id) = owner.filter(|_| !is_bare).map(|owner| owner.id) {
            self.stage.paint(on, Paint::Felt { rect, corners, of: id, is_felt });
        }
        owner
    }

    /// The height the children of `node` take below each other at `width`: for a part of the
    /// painter's own that holds a column.
    pub fn stacked(&mut self, on: &S::Floor, node: &'d Node, id: Id, width: f32) -> f32 {
        column::stacked(self, on, (node, id), width)
    }

    /// Draws them in `rect`.
    pub fn column(&mut self, on: &mut S::Floor, node: &'d Node, id: Id, rect: Rect) {
        column::column(self, on, (node, id), rect);
    }

    /// The value the control `id` shows now while the add-on says `theirs` ([`crate::state`]).
    pub fn shown<T>(&mut self, on: &S::Floor, id: Id, theirs: &T) -> T
    where
        T: Clone + PartialEq + Send + Sync + 'static,
    {
        state::shown(self, on, id, theirs)
    }

    /// The user made `mine` of the control `id`.
    pub fn changed<T>(&mut self, on: &S::Floor, id: Id, change: (&T, T))
    where
        T: Clone + PartialEq + Send + Sync + 'static,
    {
        state::changed(self, on, id, change);
    }

    /// Sends the action the node has for `on`; whether it has one.
    pub fn act(&mut self, node: &Node, on: On, value: Value) -> bool {
        let Some(action) = node.action(on) else { return false };
        self.stage.send(action, value, false);
        true
    }

    /// Does what a click on a node does; whether the add-on hears of it, so that something may open
    /// under it ([`Stage::opens_under`]). For the painter's own controls: a hand of the node's own
    /// ([`backspin_contract::view::Hand`]) answers in place of its action.
    pub fn clicked(&mut self, on: &S::Floor, node: &Node) -> bool {
        if !node.look.keeps.is_empty() {
            self.stage.keep_typed(on, &node.look.keeps);
        }
        if let Some(shows) = &node.look.shows {
            self.stage.show(shows);
        }
        if !node.look.hands.is_empty()
            && let Some(at) = self.alive.find(node)
        {
            let keys = self.stage.keys(on);
            return self.click_on(on, at, keys);
        }
        self.act(node, On::Click, Value::None)
    }

    /// Whether the wall shows what a click on `node` puts there.
    pub fn is_on_wall(&self, node: &Node) -> bool {
        let shows = node.look.shows.as_ref();
        shows.is_some_and(|shows| !shows.key.is_empty() && self.stage.is_shown(shows))
    }
}

/// Whether the app does what the hand does to it, and knows whether it has the keyboard.
fn is_answering(node: &Node) -> bool {
    matches!(nature(node).stands, Stands::Control | Stands::Line)
}

/// Whether a paint says anything about the surface under a node.
const fn has_look(seen: &Seen) -> bool {
    seen.has_surface() || seen.corners.is_some()
}

/// How a child stands across its parent, whoever says so.
pub(crate) fn stands(own: &Own, parent: Align) -> Align {
    own.room.as_deref().and_then(|own| own.stands).unwrap_or(parent)
}

#[cfg(test)]
mod tests {
    use super::before_each;

    #[test]
    fn the_gaps_around_a_part_that_folds_go_with_it_and_nothing_jumps() {
        let sum = |all: &[f32]| before_each(all.iter().copied()).iter().sum::<f32>();
        assert_eq!(before_each([1.0, 1.0, 1.0]), [0.0, 1.0, 1.0]);
        for all in [[1.0, 0.001, 1.0], [0.001, 1.0, 1.0], [1.0, 1.0, 0.001]] {
            assert!((sum(&all) - 1.0).abs() < 0.01, "{all:?}: {}", sum(&all));
        }
        assert!((sum(&[1.0, 0.5, 1.0]) - 1.5).abs() < 1e-6);
        assert_eq!(before_each([]), []);
    }
}
