//! What the hand carries over the app and lets go of: what a node makes of it, where on it, and what
//! is said about it.
//!
//! A painter knows what is carried (its framework holds it, and the wall puts clips there too),
//! where the pointer is, and when the hand lets go. The rest is here, in [`super::landing`] and in
//! [`super::ahead`], so that every painter drops alike:
//!
//! - **What a node takes is known before anything is dragged** ([`Takes`]): the words under the
//!   pointer and the mark on the node are there in the same frame, and the add-on only hears of the
//!   drop. One that is refused is told as well: what refused it says so aloud.
//! - **Before and after are along the way the neighbours stand** ([`Beside`]): above and below in a
//!   column, left and right in a row, a wrap and a grid. No author has to say it. Half of the gap
//!   to a neighbour belongs to each, so between two cards nothing else gets the drop.
//! - **What is in the hand is no place for itself**, and what is around it does not get it there:
//!   put back where it was, nothing happens. One that says why not says it ([`Takes::refuses`]).
//! - **Alt and an arrow do the same** on what has the keyboard ([`View::moves`]): along the way past
//!   the neighbour, across it into what stands beside the one it is in, a card into the next column.
//! - **A room that scrolls goes on** while something is carried near its edge ([`scrolls_at`]).

use backspin_contract::clip::ClipId;
use backspin_contract::view::{Drop, Keys, Look, Node, On, Refuses, Spot, Takes, Value};

use crate::geometry::{Pos, Rect};
use crate::id::Id;
use crate::stage::Stage;
use crate::view::View;

/// What is under the pointer while it drags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Carried {
    Clips(Vec<ClipId>),
    /// What a node of an add-on carries, and what goes with it; only that add-on's nodes take it.
    Item {
        addon: String,
        item: String,
        others: Vec<String>,
    },
}

/// How the neighbours of a node stand.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Beside {
    /// Left and right of it, not above and below.
    pub is_across: bool,
    /// What is between it and them, in points.
    pub gap: f32,
    /// They make room for what goes between them ([`super::ahead`]).
    pub is_open: bool,
}

/// A node that takes something, where the pointer is.
#[derive(Clone, Copy, Debug)]
pub struct Target<'d> {
    pub takes: &'d Takes,
    pub rect: Rect,
    pub beside: Beside,
    /// Where on it, once that is settled; else the pointer says it.
    pub held: Option<Spot>,
}

/// What a node is for what the hand carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// It has none for it: what is around it may.
    None,
    /// It is in the hand itself, and nobody gets it there.
    Itself,
    Takes,
}

/// What comes of it when the hand lets go now.
#[derive(Clone, Debug, PartialEq)]
pub struct Landing {
    /// What it does, or why it does not.
    pub says: String,
    pub is_refused: bool,
    pub mark: Mark,
    pub drop: Drop,
}

/// Where a drop goes, for the painter to show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Around(Rect),
    Line {
        from: Pos,
        to: Pos,
    },
    /// Nothing: the place itself is open, and what is carried stands there already.
    Open,
}

impl Carried {
    /// What a node of `addon` carries, `None` for one that cannot be dragged.
    pub fn by(addon: &str, look: &Look) -> Option<Self> {
        let (item, others) = look.carries()?;
        let others = others.into_iter().map(str::to_owned).collect();
        Some(Self::Item { addon: addon.to_owned(), item: item.to_owned(), others })
    }

    /// Whether a view of `addon` has anything to do with it.
    pub fn is_of(&self, addon: &str) -> bool {
        match self {
            Self::Clips(_) => true,
            Self::Item { addon: from, .. } => from == addon,
        }
    }

    /// Whether it is, or goes with, what a node of its add-on carries as `own`.
    pub fn holds(&self, own: &str) -> bool {
        match self {
            Self::Clips(_) => false,
            Self::Item { item, others, .. } => {
                item == own || others.iter().any(|other| other == own)
            }
        }
    }

    /// What a node that looks like this is for it, in a view it is for ([`Self::is_of`]).
    pub fn is_for(&self, look: &Look) -> Use {
        let Some(takes) = &look.takes else { return Use::None };
        let is_taken = match self {
            Self::Clips(_) => !takes.clips.is_empty() || !takes.moves.is_empty(),
            Self::Item { item, .. } => {
                // Refused without a word, it is for what is around the node.
                let leaves = |own: &Refuses| own.because.is_empty() && own.items.contains(item);
                let is_of_no_use = takes.items.is_empty() && takes.beside.is_empty();
                !(item.is_empty() || is_of_no_use || takes.refuses.iter().any(leaves))
            }
        };
        let is_itself = || look.drags.as_deref().is_some_and(|own| self.holds(own));
        match is_taken {
            false => Use::None,
            true if takes.refuses.is_empty() && is_itself() => Use::Itself,
            true => Use::Takes,
        }
    }

    /// What comes of it at `at`. `from` is the key of what the wall shows, where the user takes the
    /// clips out of that ([`Takes::moves`]).
    pub fn lands(&self, on: &Target<'_>, at: Pos, from: Option<String>) -> Landing {
        let takes = on.takes;
        match self {
            Self::Clips(clips) => {
                let from = from.filter(|_| !takes.moves.is_empty());
                let is_move = from.is_some() || takes.clips.is_empty();
                let says = if is_move { &takes.moves } else { &takes.clips };
                Landing {
                    says: says.of(clips.len()),
                    is_refused: false,
                    mark: Mark::Around(on.rect),
                    drop: Drop { clips: clips.clone(), from, ..Drop::default() },
                }
            }
            Self::Item { item, others, .. } => {
                let spot = on.spot(at);
                let refusal = refusal(takes, item, others, spot);
                let says = if spot == Spot::On { &takes.items } else { &takes.beside };
                Landing {
                    says: refusal.unwrap_or(says).to_owned(),
                    is_refused: refusal.is_some(),
                    mark: on.mark(spot),
                    drop: Drop {
                        item: Some(item.clone()),
                        others: others.clone(),
                        spot,
                        ..Drop::default()
                    },
                }
            }
        }
    }
}

/// Why one of them is not taken there: then none is.
fn refusal<'a>(takes: &'a Takes, item: &str, others: &[String], spot: Spot) -> Option<&'a str> {
    let all = std::iter::once(item).chain(others.iter().map(String::as_str));
    all.into_iter().find_map(|own| takes.refusal(own, spot))
}

impl Target<'_> {
    /// Where the pointer has to be: half of the gap to its neighbours is its own, where they have an
    /// order.
    pub fn reach(&self) -> Rect {
        let Rect { mut min, mut max } = self.rect;
        if !self.takes.beside.is_empty() {
            let half = self.beside.gap / 2.0;
            let (x, y) = if self.beside.is_across { (half, 0.0) } else { (0.0, half) };
            (min, max) = (Pos::new(min.x - x, min.y - y), Pos::new(max.x + x, max.y + y));
        }
        Rect { min, max }
    }

    /// On it, or before or after it at its edges, where it has an order.
    pub(super) fn spot(&self, at: Pos) -> Spot {
        if let Some(own) = self.held {
            return own;
        }
        let Rect { min, max } = self.rect;
        let (from, to, at) =
            if self.beside.is_across { (min.x, max.x, at.x) } else { (min.y, max.y, at.y) };
        let is_by_order_alone = self.takes.items.is_empty();
        let edge = match (self.takes.beside.is_empty(), is_by_order_alone) {
            (true, _) => return Spot::On,
            (false, true) => (to - from) / 2.0,
            (false, false) => (to - from) / 4.0,
        };
        if at < from + edge {
            Spot::Before
        } else if at > to - edge || is_by_order_alone {
            Spot::After
        } else {
            Spot::On
        }
    }

    /// A line stands in the middle of the gap.
    fn mark(&self, spot: Spot) -> Mark {
        let Rect { min, max } = self.reach();
        let line = |from, to| Mark::Line { from, to };
        match (spot, self.beside.is_across) {
            (Spot::On, _) => Mark::Around(self.rect),
            (Spot::Before, false) => line(min, Pos::new(max.x, min.y)),
            (Spot::After, false) => line(Pos::new(min.x, max.y), max),
            (Spot::Before, true) => line(min, Pos::new(min.x, max.y)),
            (Spot::After, true) => line(Pos::new(max.x, min.y), max),
        }
    }
}

/// So near its edge a room begins to scroll, in points, and never more than a quarter of it.
const NEAR: f32 = 48.0;
/// The most it scrolls in a second, at the edge itself.
const FASTEST: f32 = 900.0;

/// How fast a room between `from` and `to` scrolls while something is carried at `at`, in points a
/// second: towards its start below zero, towards its end above it.
pub fn scrolls_at(at: f32, (from, to): (f32, f32)) -> f32 {
    let near = NEAR.min((to - from) / 4.0);
    if near <= 0.0 || at < from || at > to {
        return 0.0;
    }
    let part = |distance: f32| (1.0 - distance / near).clamp(0.0, 1.0);
    // Slowly at first, so that a card is still put between two near the edge.
    let by = |distance: f32| part(distance).powi(2) * FASTEST;
    by(to - at) - by(at - from)
}

/// Where a node stands among its neighbours.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Among {
    /// What they all stand in.
    parent: Option<Id>,
    /// Where that begins; it moves when it scrolls.
    pub from: Pos,
    pub beside: Beside,
    /// The innermost node around them that takes something, in [`View::order`].
    around: Option<usize>,
}

impl Among {
    /// Of the parts of the node `id`, which stands there itself.
    pub fn of_parts(self, id: Id, beside: Beside, from: Pos) -> Self {
        Self { parent: Some(id), from, beside, around: self.around }
    }
}

/// A node that can be dragged or takes something, in the order they are drawn.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ordered<'d> {
    node: &'d Node,
    /// What the painter was asked about ([`Stage::touch`]).
    id: Id,
    stands: Among,
}

/// The arrows with the way they go and whether that is towards the start.
const WAYS: [(&str, bool, bool); 4] = [
    ("ArrowLeft", true, true),
    ("ArrowRight", true, false),
    ("ArrowUp", false, true),
    ("ArrowDown", false, false),
];

#[expect(clippy::multiple_inherent_impl, reason = "what the hands do stands in files of its own")]
impl<'d, S: Stage<'d>> View<'d, S> {
    /// Notes a node with something to drag or to take, before its parts are drawn.
    pub(crate) fn ordered(&mut self, node: &'d Node, id: Id) {
        if node.look.drags.is_none() && node.look.takes.is_none() {
            return;
        }
        if node.look.takes.is_some() {
            self.given.holds.around = Some(self.order.len());
        }
        self.order.push(Ordered { node, id, stands: self.given.stands });
    }

    /// Alt and an arrow on what has the keyboard and can be dragged: the drop that does the same.
    /// Whether it did.
    pub(crate) fn moves(&mut self, on: &S::Floor) -> bool {
        let is_held =
            |own: &Ordered<'_>| own.node.look.drags.is_some() && self.stage.has_focus(on, own.id);
        let Some(now) = self.order.iter().position(is_held) else { return false };
        let only_alt = |keys: Keys| keys == Keys { alt: true, ..Keys::default() };
        for (key, is_across, is_before) in WAYS {
            let Some((to, spot)) = beyond(&self.order, now, (is_across, is_before)) else {
                continue;
            };
            if self.stage.key(on, key, &only_alt).is_none() {
                continue;
            }
            let carried = self.order.get(now).and_then(|own| own.node.look.carries());
            let Some((item, others)) = carried else { return false };
            let others = others.into_iter().map(str::to_owned).collect();
            let drop = Drop { item: Some(item.to_owned()), others, spot, ..Drop::default() };
            self.act(to, On::Drop, Value::Drop(drop));
            return true;
        }
        false
    }
}

/// Who gets what stands at `now` when it goes that way, and where on them.
fn beyond<'d>(
    order: &[Ordered<'d>],
    now: usize,
    (is_across, is_before): (bool, bool),
) -> Option<(&'d Node, Spot)> {
    let next = |at: usize| {
        let parent = order.get(at)?.stands.parent;
        let is_beside = |own: &Ordered<'_>| own.stands.parent == parent;
        let to = if is_before {
            order.get(..at)?.iter().rposition(is_beside)?
        } else {
            at + 1 + order.get(at + 1..)?.iter().position(is_beside)?
        };
        let to = order.get(to)?;
        Some((to.node, to.node.look.takes.as_ref()?))
    };
    let own = order.get(now)?.stands;
    if own.beside.is_across == is_across {
        let (to, takes) = next(now)?;
        let spot = if is_before { Spot::Before } else { Spot::After };
        return (!takes.beside.is_empty()).then_some((to, spot));
    }
    let around = own
        .around
        .filter(|at| order.get(*at).is_some_and(|own| own.stands.beside.is_across == is_across))?;
    let (to, takes) = next(around)?;
    (!takes.items.is_empty()).then_some((to, Spot::On))
}

#[cfg(test)]
mod tests {
    use backspin_contract::view::{Counted, Kind};

    use super::*;

    fn takes(items: &str, beside: &str) -> Takes {
        Takes { items: items.into(), beside: beside.into(), ..Takes::default() }
    }

    fn item(own: &str) -> Carried {
        Carried::Item { addon: "a".into(), item: own.into(), others: Vec::new() }
    }

    const ROOM: Rect = Rect::new(Pos::new(0.0, 100.0), Pos::new(200.0, 140.0));

    fn at(carried: &Carried, takes: &Takes, is_across: bool, pos: [f32; 2]) -> Landing {
        let beside = Beside { is_across, gap: 8.0, is_open: false };
        let on = Target { takes, rect: ROOM, beside, held: None };
        carried.lands(&on, Pos::new(pos[0], pos[1]), None)
    }

    #[test]
    fn an_item_goes_before_after_or_into_a_line_and_a_refused_one_says_why() {
        let refuses = |items: &str, because: &str, beside| Refuses {
            items: vec![items.into()],
            because: because.into(),
            beside,
        };
        let takes = Takes {
            refuses: vec![
                refuses("aces", "A collection cannot go inside itself", None),
                refuses("twin", "There is one of that name already", Some(true)),
            ],
            ..takes("Move into Aces", "Move here")
        };
        let at = |own: &str, y: f32| {
            let own = at(&item(own), &takes, false, [50.0, y]);
            (own.says, own.is_refused, own.drop.spot)
        };
        assert_eq!(at("clutch", 104.0), ("Move here".into(), false, Spot::Before));
        assert_eq!(at("clutch", 120.0), ("Move into Aces".into(), false, Spot::On));
        assert_eq!(at("clutch", 138.0), ("Move here".into(), false, Spot::After));
        let itself = "A collection cannot go inside itself";
        assert_eq!(at("aces", 104.0), (itself.into(), true, Spot::Before));
        assert_eq!(at("aces", 120.0), (itself.into(), true, Spot::On));
        let twin = "There is one of that name already";
        assert_eq!(at("twin", 104.0), (twin.into(), true, Spot::Before));
        assert_eq!(at("twin", 120.0), ("Move into Aces".into(), false, Spot::On));
    }

    #[test]
    fn beside_each_other_before_is_left_and_after_is_right() {
        let order = takes("", "Move here");
        let one = item("one");
        let left = at(&one, &order, true, [99.0, 139.0]);
        assert_eq!(left.drop.spot, Spot::Before, "the upper and the lower edge say nothing");
        let line = |x| Mark::Line { from: Pos::new(x, 100.0), to: Pos::new(x, 140.0) };
        assert_eq!(left.mark, line(-4.0), "in the middle of the gap");
        let right = at(&one, &order, true, [100.0, 101.0]);
        assert_eq!((right.drop.spot, right.says.as_str()), (Spot::After, "Move here"));
        assert_eq!(right.mark, line(204.0));
        assert_eq!(at(&one, &takes("Into it", ""), true, [1.0, 101.0]).mark, Mark::Around(ROOM));
    }

    #[test]
    fn what_goes_together_lands_together_or_not_at_all() {
        let mut look = Look { drags: Some("two".into()), ..Look::default() };
        look.drags_too = ["one", "two", "three"].map(String::from).to_vec();
        let all = Carried::by("a", &look).expect("it is dragged");
        assert!(all.holds("two") && all.holds("three") && !all.holds("four"));
        let mut own = takes("Into it", "");
        let landing = at(&all, &own, false, [50.0, 120.0]);
        assert_eq!(landing.drop.item.as_deref(), Some("two"));
        assert_eq!(landing.drop.others, ["one", "three"], "in their order, without itself");
        own.refuses.push(Refuses {
            items: vec!["three".into()],
            because: "Full".into(),
            beside: None,
        });
        let landing = at(&all, &own, false, [50.0, 120.0]);
        assert_eq!((landing.says.as_str(), landing.is_refused), ("Full", true));
        look.drags = Some("four".into());
        let alone = Carried::by("a", &look).expect("it is dragged");
        assert_eq!(alone, item("four"), "one that is not picked goes by itself");
    }

    #[test]
    fn clips_are_added_or_taken_along_and_items_stay_in_their_add_on() {
        let says = |own: &str| Counted { one: own.into(), many: format!("{own} {{count}}") };
        let clips = Carried::Clips(vec![ClipId(4), ClipId(5)]);
        let both = Takes { clips: says("Add"), moves: says("Move"), ..Takes::default() };
        let on = Target { takes: &both, rect: ROOM, beside: Beside::default(), held: None };
        assert_eq!(clips.lands(&on, ROOM.min, None).says, "Add 2");
        let moved = clips.lands(&on, ROOM.min, Some("aces".into()));
        assert_eq!((moved.says.as_str(), moved.drop.from.as_deref()), ("Move 2", Some("aces")));
        let look = |takes: &Takes| Look { takes: Some(takes.clone()), ..Look::default() };
        assert!(clips.is_of("b") && item("one").is_of("a") && !item("one").is_of("b"));
        assert_eq!(clips.is_for(&look(&both)), Use::Takes);
        assert_eq!(item("one").is_for(&look(&both)), Use::None);
        let items = look(&takes("Into it", ""));
        assert_eq!(item("one").is_for(&items), Use::Takes);
        assert_eq!(clips.is_for(&items), Use::None);
    }

    #[test]
    fn what_is_in_the_hand_is_no_place_for_itself_unless_it_says_why() {
        let mut own = Look { drags: Some("one".into()), ..Look::default() };
        own.takes = Some(takes("", "Move here"));
        assert_eq!(item("one").is_for(&own), Use::Itself);
        assert_eq!(item("two").is_for(&own), Use::Takes);
        let both =
            Carried::Item { addon: "a".into(), item: "two".into(), others: vec!["one".into()] };
        assert_eq!(both.is_for(&own), Use::Itself, "it goes with the other");
        let because = "It cannot go into itself".into();
        let refuses = Refuses { items: vec!["one".into()], because, beside: None };
        own.takes.as_mut().expect("it takes some").refuses.push(refuses);
        assert_eq!(item("one").is_for(&own), Use::Takes, "it says so under the pointer");
        own.takes.as_mut().expect("it takes some").refuses[0].because.clear();
        assert_eq!(item("one").is_for(&own), Use::None, "not a word: it is for what is around it");
    }

    #[test]
    fn a_room_scrolls_faster_the_nearer_its_edge_is() {
        let speed = |at| scrolls_at(at, (0.0, 400.0));
        assert_eq!([speed(200.0), speed(-1.0), speed(401.0)], [0.0; 3]);
        assert!(speed(0.0) <= -FASTEST && speed(20.0) < speed(40.0) && speed(40.0) < 0.0);
        assert!(speed(400.0) >= FASTEST && speed(370.0) > 0.0);
        assert_eq!(scrolls_at(5.0, (5.0, 5.0)), 0.0, "a room of no size");
    }

    /// Two columns beside each other, each a node that takes cards, with three and one in them.
    #[test]
    fn the_arrows_go_past_a_neighbour_and_into_the_next_column() {
        let node = |name: &str, takes: Takes, is_card: bool| {
            let mut own = Node::from(Kind::Column);
            own.key = name.into();
            own.look.drags = is_card.then(|| name.into());
            own.look.takes = Some(takes);
            own
        };
        let [first, second] = ["first", "second"].map(|own| node(own, takes("Into it", ""), false));
        let cards = ["one", "two", "three", "four"].map(|own| node(own, takes("", "Here"), true));
        let id = |own: &str| Id::of(own);
        let way = |is_across| Beside { is_across, ..Beside::default() };
        let of_row = Among::default().of_parts(id("row"), way(true), Pos::default());
        let in_column = |name: &str, around: usize| Among {
            around: Some(around),
            ..of_row.of_parts(id(name), way(false), Pos::default())
        };
        let ordered = |node, stands| Ordered { node, id: id("any"), stands };
        let [one, two, three, four] = &cards;
        let order = [
            ordered(&first, of_row),
            ordered(one, in_column("first", 0)),
            ordered(two, in_column("first", 0)),
            ordered(three, in_column("first", 0)),
            ordered(&second, of_row),
            ordered(four, in_column("second", 4)),
        ];
        let goes = |now: usize, key: &str| {
            let (_, is_across, is_before) =
                *WAYS.iter().find(|(own, ..)| *own == key).expect("an arrow");
            let (to, spot) = beyond(&order, now, (is_across, is_before))?;
            Some((to.key.as_str(), spot))
        };
        assert_eq!(goes(2, "ArrowUp"), Some(("one", Spot::Before)));
        assert_eq!(goes(2, "ArrowDown"), Some(("three", Spot::After)));
        assert_eq!(goes(2, "ArrowRight"), Some(("second", Spot::On)));
        assert_eq!(goes(5, "ArrowLeft"), Some(("first", Spot::On)));
        let ends = [(1, "ArrowUp"), (3, "ArrowDown"), (2, "ArrowLeft"), (5, "ArrowRight")];
        for (now, key) in ends {
            assert_eq!(goes(now, key), None, "{key} at {now}");
        }
    }
}
