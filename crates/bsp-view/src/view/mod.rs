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
//!   what is left, and those that scroll give way ([`View::gives_way`]).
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

mod draws;

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasherDefault;
use std::rc::Rc;

use backspin_contract::link::Cause;
use backspin_contract::view::{Align, Around, Axis, Kind, Letters, Node, On, Room, Scrolls, Value};

use crate::alive::Alive;
use crate::geometry::{Inset, Rect};
use crate::hands::ahead::{Drag, makes_room};
use crate::hands::drops::{Among, Beside, Ordered};
use crate::hands::under::Under;
use crate::id::{Id, Mix};
use crate::kind::{Gives, Stands, Widget, column, list, nature, table, widget};
use crate::paint::surface::{Group, Rgba};
use crate::probe::Probe;
use crate::stage::{Scrolled, Stage};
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
    /// How much of what the user did it is done with, whether it showed something then or not: what
    /// goes on is told no faster (`crate::hands::acts`).
    pub heard: u64,
    /// Whether the texts being drawn stand in the middle.
    pub is_centred: bool,
    /// Whether the tree being drawn has lines to fold, which keep room for a caret.
    pub has_carets: bool,
    /// How surfaces stand beside each other, where the painter has a rule for that.
    pub lane: Option<Lane>,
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
    /// What can be dragged or takes something.
    pub(crate) order: Vec<Ordered<'d>>,
    /// Something is carried, or was a moment ago.
    pub(crate) drag: Option<Box<Drag<'d>>>,
    /// What is done to all around the node being drawn, from the outermost, as the pointer finds it.
    pub(crate) groups: Vec<Group>,
    pub(crate) given: Given,
    /// In so many seconds something is due.
    pub(crate) due: Option<f64>,
    /// The tool that watches it ([`Self::watched`]).
    pub(crate) probe: Option<Rc<Probe>>,
}

/// How the surfaces of a row stand beside each other over the app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lane {
    /// Between two of them, where their row names no gap.
    pub gap: f32,
    /// The most that one is wide which names its width in points.
    pub most: f32,
}

/// What a node hands down to what stands in it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Given {
    /// The room a condition asks for ([`backspin_contract::view::Cond::Wide`]).
    pub width: f32,
    pub set: Letters,
    pub ink: Option<Rgba>,
    /// Where the node being drawn stands, and where its parts do.
    pub stands: Among,
    pub holds: Among,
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
    all.filter(|(_, child)| !child.kind.is_nothing())
        .map(move |(index, child)| (child, child_id((node, id), child, index)))
}

/// Where the state of the child at `index` of a node hangs: on what it is called, or on its place. For a
/// row of a long list that is its number in the list, which stays while other rows are made around it.
pub fn child_id((node, id): (&Node, Id), child: &Node, index: usize) -> Id {
    id_of(child, id, || id.with(list::number(node, index)))
}

/// The same for the tool at `index` of the node `id`.
pub fn tool_id(id: Id, tool: &Node, index: usize) -> Id {
    id_of(tool, id.with("tools"), || id.with(("tool", index)))
}

/// The same for a node that is all there is at `place`: a view, or what opens over another node.
pub fn root_id(place: Id, node: &Node) -> Id {
    id_of(node, place, || place)
}

/// The id of a node: by what it is called among those in `all`, or by the `place` it has there. It is
/// called by its key, by the components that drew it, or by both. Wherever a node is measured, listed or
/// drawn, its id comes from here, so with another name it is another node in all of them.
pub fn id_of(node: &Node, all: Id, place: impl FnOnce() -> Id) -> Id {
    match (&*node.key, &*node.drawn_by) {
        ("", "") => place(),
        (key, "") => all.with(key),
        name => all.with(name),
    }
}

/// The parts of a [`Kind::Sheet`] in the order of the contract, each with its id: its head, its view,
/// its foot, the button before it and the one after it. A node of another kind is the view itself.
pub fn sheet_parts(node: &Node, id: Id) -> [Option<(&Node, Id)>; 5] {
    if !matches!(node.kind, Kind::Sheet(_)) {
        return [None, Some((node, id)), None, None, None];
    }
    std::array::from_fn(|at| {
        let own = node.children.get(at).filter(|own| !own.kind.is_nothing())?;
        Some((own, child_id((node, id), own, at)))
    })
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

/// Whether a node is one of the app's controls, which stands as it is in a line of words, a
/// settings row and a layout alike.
pub fn is_control(node: &Node) -> bool {
    matches!(nature(node).stands, Stands::Control)
}

/// How the parts of a node stand that asks for this room.
fn parts_beside(node: &Node, own: &Own) -> Beside {
    let said = own.room.as_deref();
    let is_across = match node.kind {
        Kind::Wrap | Kind::Grid { .. } => true,
        Kind::Row => said.and_then(|own| own.runs) != Some(Axis::Down),
        Kind::Scroll => said.and_then(|own| own.scrolls).unwrap_or_default().way == Axis::Across,
        _ => said.and_then(|own| own.runs) == Some(Axis::Across) && !column::is_settings_card(node),
    };
    let [across, down] = own.gap;
    Beside { is_across, gap: if is_across { across } else { down }, is_open: makes_room(node) }
}

/// Whether it is a row of cards that stand over the app.
fn holds_surfaces(node: &Node) -> bool {
    matches!(node.kind, Kind::Row)
        && node.children.iter().any(|own| matches!(own.kind, Kind::Surface))
}

/// Whether a click on a node does something.
pub fn takes_click(node: &Node) -> bool {
    let look = &node.look;
    node.action(On::Click).is_some() || look.shows.is_some() || look.clip.is_some()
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
    /// A frame of a view the add-on has answered in so often, and is so far with what it `heard`.
    pub fn new(stage: S, answers: u64, heard: u64) -> Self {
        Self {
            stage,
            answers,
            heard,
            is_centred: false,
            has_carets: false,
            lane: None,
            widths: ByNode::default(),
            heights: ByNode::default(),
            rooms: ByNode::default(),
            columns: ByNode::default(),
            shares: ByNode::default(),
            lined: HashSet::default(),
            alive: Alive::default(),
            under: Under::default(),
            order: Vec::new(),
            drag: None,
            groups: Vec::new(),
            given: Given::default(),
            due: None,
            probe: None,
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
        let lane = self.lane.filter(|_| holds_surfaces(node)).map(|own| own.gap);
        let usual = look.gap.map_or(lane.unwrap_or(nature.gap), look::space);
        let is_beside = matches!((&node.kind, &width), (Kind::Surface, Some(Long::Points(_))));
        let most = self.lane.filter(|_| is_beside).map_or(f32::INFINITY, |own| own.most);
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
                size(said.and_then(|own| own.most_width).or(look.max_width), f32::INFINITY)
                    .min(most),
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

    /// Where `node` stands in the stack it is in, in shares of the stack, and which point of the node
    /// stands there, in shares of the node; `None` for one that says nothing about it.
    pub(crate) fn stands_at(&mut self, node: &'d Node) -> Option<([f32; 2], [f32; 2])> {
        let at = self.alive.find(node)?;
        let look = &node.look;
        let says = |own: &backspin_contract::view::Paint| own.at.is_some();
        let is_said = look.paint.as_deref().is_some_and(says)
            || look.when.iter().any(|own| says(&own.paint))
            || look.appears.as_deref().is_some_and(|own| says(&own.from));
        if !is_said {
            return None;
        }
        let paint = self.paint_of(at).0;
        paint.at.map(|at| (at, paint.by.unwrap_or(at)))
    }

    /// Where the children of `node` stand across the direction they run in.
    pub(crate) fn align(&mut self, node: &Node) -> Align {
        self.room(node).and_then(|own| own.align).unwrap_or(node.look.align)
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

    /// Whether `node` scrolls in a room that is lower than it, so that it can fill one.
    pub fn gives_way(&mut self, on: &S::Floor, node: &'d Node) -> bool {
        let has_height = node.look.room.as_deref().is_some_and(|own| own.height.is_some());
        node.look.height.is_none()
            && !has_height
            && match nature(node).gives {
                Gives::Way => true,
                Gives::WithParts => node.children.iter().any(|own| self.gives_way(on, own)),
                Gives::AsItIs => S::own_gives_way(self, on, node),
            }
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
    /// among them, and what is carried stands where it goes.
    pub(crate) fn children(&mut self, node: &'d Node, id: Id) -> Vec<(&'d Node, Id)> {
        let mut all: Vec<_> = children(node, id).collect();
        if let Some(drag) = &self.drag {
            drag.order(id, &mut all);
        }
        if self.alive.is_on {
            all.retain(|(child, _)| self.own(child).presence > 0.0);
        }
        all
    }

    /// Calls `look` with `node` and everything in it that takes room now, after [`Self::begin`]. It
    /// says whether what is in the node is looked at too.
    pub fn each_there(
        &mut self,
        node: &'d Node,
        id: Id,
        look: &mut dyn FnMut(&mut Self, &'d Node, Id) -> bool,
    ) {
        let own = self.own(node);
        if own.presence <= 0.0 || !look(self, node, id) {
            return;
        }
        let before = self.give(&own, own.fixed());
        for (child, id) in self.children(node, id) {
            self.each_there(child, id, look);
        }
        self.given = before;
    }

    /// Whether `node`, which [`Self::each_there`] looks at, is hidden: it keeps its room.
    pub fn is_hidden(&self, node: &Node) -> bool {
        let look = &node.look;
        let is_first = look.paint.as_deref().and_then(|own| own.is_hidden).unwrap_or_default();
        if !is_first && !look.when.iter().any(|own| own.paint.is_hidden == Some(true)) {
            return false;
        }
        let now = |at| {
            let hidden = |eyes: &dyn Around| look.now(eyes, true).0.is_hidden.unwrap_or_default();
            self.alive.ask(at, self.given.width, hidden)
        };
        self.alive.find(node).map_or(is_first, now)
    }

    /// The room a condition of the node that is looked at asks for: as wide as it can be at most.
    pub const fn room_wide(&self) -> f32 {
        self.given.width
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
        let mut width = own.clamped(width);
        if let Some(fixed) = own.fixed().filter(|_| own.grow <= 0.0) {
            // The first node of a view is asked for all the room there is.
            width = width.min(fixed);
        }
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

    /// The height the children of `node` take below each other at `width`: for a part of the
    /// painter's own that holds a column.
    pub fn stacked(&mut self, on: &S::Floor, node: &'d Node, id: Id, width: f32) -> f32 {
        column::stacked(self, on, (node, id), width)
    }

    /// Draws them in `rect`.
    pub fn column(&mut self, on: &mut S::Floor, node: &'d Node, id: Id, rect: Rect) {
        column::column(self, on, (node, id), rect);
    }

    /// [`Self::column`] for a part that has no other room: they scroll in `rect` where they are higher
    /// and nothing in them does.
    pub fn filled(&mut self, on: &mut S::Floor, node: &'d Node, id: Id, rect: Rect) {
        let high = self.stacked(on, node, id, rect.width());
        let fits = high <= rect.height() + 0.5;
        if fits || node.children.iter().any(|own| self.gives_way(on, own)) {
            self.given.holds.from = rect.min;
            return self.column(on, node, id, rect);
        }
        let scroll = Scrolled { id, rect, how: Scrolls::default(), stops: &[] };
        let long = |view: &mut Self, on: &S::Floor, width| view.stacked(on, node, id, width);
        S::scroll(self, on, scroll, long, |view, on, whole| {
            view.given.holds.from = whole.min;
            view.column(on, node, id, whole);
        });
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
        let cause = if on == On::Arrive { Cause::Arrival } else { Cause::User };
        self.stage.send(action, value, cause);
        true
    }

    /// Does what a click on a node does; whether the add-on hears of it, so that something may open
    /// under it ([`Stage::opens_under`]). For the painter's own controls: a hand of the node's own
    /// ([`backspin_contract::view::Hand`]) answers in place of its action.
    pub fn clicked(&mut self, on: &S::Floor, node: &Node) -> bool {
        self.keeps_and_shows(on, node);
        let keys = self.stage.keys(on);
        let its_own = self.alive.find(node).and_then(|at| self.click_of_its_own(at, keys));
        its_own.unwrap_or_else(|| self.act(node, On::Click, Value::None))
    }

    /// What a click on a node does in the app, whoever hears of it.
    pub(crate) fn keeps_and_shows(&mut self, on: &S::Floor, node: &Node) {
        if !node.look.keeps.is_empty() {
            self.stage.keep_typed(on, &node.look.keeps);
        }
        if let Some(shows) = &node.look.shows {
            self.stage.show(shows);
        }
    }

    /// Whether the wall shows what a click on `node` puts there.
    pub fn is_on_wall(&self, node: &Node) -> bool {
        let shows = node.look.shows.as_ref();
        shows.is_some_and(|shows| !shows.key.is_empty() && self.stage.is_shown(shows))
    }

    /// Whether `node` is lit: the add-on says so, the wall shows what a click on it puts there, or
    /// it is a clip the user selected.
    pub fn is_lit(&self, node: &Node) -> bool {
        node.look.is_selected || self.is_on_wall(node) || self.is_picked(node)
    }

    /// Whether `node` is a clip the user selected.
    pub(crate) fn is_picked(&self, node: &Node) -> bool {
        node.look.clip.is_some_and(|clip| self.stage.is_picked(clip))
    }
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
