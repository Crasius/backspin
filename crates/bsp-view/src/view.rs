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
//! [`Align::Baseline`]: backspin_contract::view::Align::Baseline

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasherDefault;

use backspin_contract::view::{Kind, Node, On, Value};

use crate::geometry::Rect;
use crate::id::{Id, Mix};
use crate::kind::{Gives, Here, Owner, Stands, Widget, column, nature, table, widget};
use crate::stage::{Color, Paint, Reach, Round, Stage};
use crate::{look, state};

type ByNode<K, V> = HashMap<K, V, BuildHasherDefault<Mix>>;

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
    /// The answers of this frame, by the node's address: a row inside a row asks for them again.
    pub(crate) widths: ByNode<usize, f32>,
    pub(crate) leasts: ByNode<usize, f32>,
    pub(crate) heights: ByNode<(usize, u32), f32>,
    /// The tables and lists whose rows are lined up already, and those rows.
    pub(crate) lined: HashSet<usize, BuildHasherDefault<Mix>>,
    tree: std::marker::PhantomData<&'d Node>,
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

pub(crate) fn address(node: &Node) -> usize {
    std::ptr::from_ref(node).addr()
}

/// Whether `node` scrolls in a room that is lower than it, so that it can fill one.
pub fn gives_way(node: &Node) -> bool {
    node.look.height.is_none()
        && match nature(node).gives {
            Gives::Way => true,
            Gives::WithParts => node.children.iter().any(gives_way),
        }
}

/// Whether a node is as wide as the column it stands in; a control is as wide as it likes, and so is
/// what has a size of its own.
pub(crate) fn is_block(node: &Node) -> bool {
    node.look.grow > 0.0 || nature(node).is_block
}

/// Its share of the room left over.
pub(crate) const fn grows(node: &Node) -> f32 {
    if matches!(node.kind, Kind::Spacer) { node.look.grow.max(1.0) } else { node.look.grow }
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

/// Around the children of `node`.
pub(crate) fn pad(node: &Node) -> f32 {
    node.look.pad.map_or_else(|| nature(node).pad, look::space)
}

impl<'d, S: Stage<'d>> View<'d, S> {
    pub fn new(stage: S, answers: u64) -> Self {
        Self {
            stage,
            answers,
            is_centred: false,
            has_carets: false,
            widths: ByNode::default(),
            leasts: ByNode::default(),
            heights: ByNode::default(),
            lined: HashSet::default(),
            tree: std::marker::PhantomData,
        }
    }

    /// The width `node` likes.
    pub fn wide(&mut self, on: &S::Floor, node: &'d Node, id: Id) -> f32 {
        if let Some(width) = node.look.width {
            return width;
        }
        if let Some(width) = self.widths.get(&address(node)) {
            return *width;
        }
        table::line_up(self, on, node, id);
        let own = widget!(node, own => own.wide(self, on, (node, id), false));
        let most = node.look.max_width.unwrap_or(f32::INFINITY);
        let own = (own + 2.0 * pad(node)).ceil().min(most);
        self.widths.insert(address(node), own);
        own
    }

    /// [`Self::wide`] without rounding, for words and controls that stand in a line of words or of
    /// pills: what follows one starts where it ends.
    pub fn exactly_wide(&mut self, on: &S::Floor, node: &'d Node, id: Id) -> f32 {
        let is_plain = node.look.width.is_none() && node.look.max_width.is_none();
        if is_plain && nature(node).is_exact && pad(node) <= 0.0 {
            return widget!(node, own => own.wide(self, on, (node, id), true));
        }
        self.wide(on, node, id)
    }

    /// The least width at which `node` can still be read.
    pub fn least(&mut self, on: &S::Floor, node: &'d Node, id: Id) -> f32 {
        if let Some(width) = node.look.width {
            return width;
        }
        if let Some(width) = self.leasts.get(&address(node)) {
            return *width;
        }
        table::line_up(self, on, node, id);
        widget!(node, own => own.least(self, on, (node, id)))
    }

    /// The height of `node` at `width`.
    pub fn high(&mut self, on: &S::Floor, node: &'d Node, id: Id, width: f32) -> f32 {
        // A wrap's is the one of its first line.
        if let Some(height) = node.look.height.filter(|_| !matches!(node.kind, Kind::Wrap)) {
            return height;
        }
        let width = width.min(node.look.max_width.unwrap_or(f32::INFINITY));
        let key = (address(node), width.to_bits());
        if let Some(height) = self.heights.get(&key) {
            return *height;
        }
        table::line_up(self, on, node, id);
        let pad = pad(node);
        let inner = (width - 2.0 * pad).max(0.0);
        let own = widget!(node, own => own.high(self, on, (node, id), inner));
        let own = (own + 2.0 * pad).ceil();
        self.heights.insert(key, own);
        own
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
        S::inside(self, on, node, id, rect, |view, on| {
            let stands = nature(node).stands;
            let here = match stands {
                Stands::Control | Stands::Line => Here { node, id, rect, owner: None },
                Stands::Plate | Stands::Bare | Stands::Card => {
                    let owner = view.surface(on, (node, id), rect, stands);
                    Here { node, id, rect: rect.shrink(pad(node)), owner }
                }
            };
            widget!(node, own => own.draw(view, on, here));
        });
    }

    /// What lies under a node that is no control: a card's surface, and the plate of what can be
    /// clicked; who it is when the user can click it.
    fn surface(
        &mut self,
        on: &mut S::Floor,
        (node, id): (&'d Node, Id),
        rect: Rect,
        stands: Stands,
    ) -> Option<Owner> {
        let is_selected = node.look.is_selected || self.is_on_wall(node);
        let id = id.with("surface");
        let reach = Reach::of(node, id, rect, is_selected);
        let owner = reach.map(|reach| {
            let touch = self.stage.touch(on, reach);
            if touch.is_double_clicked && node.action(On::Open).is_some() {
                self.act(node, On::Open, Value::None);
            } else if touch.is_clicked && takes_click(node) && self.clicked(on, node) {
                self.stage.opens_under(id, rect);
            }
            Owner { id, is_hovered: touch.is_hovered }
        });
        let owner = owner.filter(|_| is_clickable(node));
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
        if of.is_some() || fill != Color::Clear || edge.is_some() {
            self.stage.paint(on, Paint::Plate { rect, round, fill, of, edge });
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
        self.stage.send(action, value);
        true
    }

    /// Does what a click on a node does; whether the add-on hears of it, so that something may open
    /// under it ([`Stage::opens_under`]).
    pub fn clicked(&mut self, on: &S::Floor, node: &Node) -> bool {
        if !node.look.keeps.is_empty() {
            self.stage.keep_typed(on, &node.look.keeps);
        }
        if let Some(shows) = &node.look.shows {
            self.stage.show(shows);
        }
        self.act(node, On::Click, Value::None)
    }

    /// Whether the wall shows what a click on `node` puts there.
    pub fn is_on_wall(&self, node: &Node) -> bool {
        let shows = node.look.shows.as_ref();
        shows.is_some_and(|shows| !shows.key.is_empty() && self.stage.is_shown(shows))
    }
}
