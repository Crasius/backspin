//! How those who stand in a place stand to each other, where the add-on whose place it is says so:
//! in a region it opens (`Kind::Arranged`), or in what it shows instead of an area (`Kind::Added`).
//!
//! It becomes a tree of nodes with a `Kind::Guest` where each of them goes, once a frame with the
//! rest of the composition ([`super::composed`]), and that is drawn as every other tree is, in the
//! look of the add-on that arranges.
//!
//! - **The app's own ways** ([`Arrange`]) are laid out here, at once, without a word of the add-on.
//!   Its own tree was made for those it knew. Whom it did not know stands below that tree until it
//!   has answered. Whom it knew and does not show, for it put them nowhere or where nothing is drawn
//!   now, is found behind "More", a part of its own too ([`Arranged::left_out`]).
//! - **Only what is there has a place.** What the add-on puts around some alone goes with the last
//!   of them. With tabs and folds, which show who is there before anybody has said what,
//!   a contribution says that itself (`.when(..)`).
//! - **A tab that is not picked is not asked.** What it knew stays while its place stands
//!   ([`Places::keeps`]). The user's pick holds for the place, and is where the next place of that
//!   name begins.
//! - **The add-on can open a tab** ([`How::open`]) and hears which one the user picks. The last of
//!   the two holds: the user's until the add-on says another one than it did when they picked.
//! - The view's own parts in an area come first, each as the view says it. They are copied into the
//!   tree, so all that is in them, what the view stands around too, works there as anywhere in it.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::view::{Arrange, Arranged as How, Choice, Icon, Kind, Node};
use bsp_view::{Id, Size};
use egui::Ui;
use ui_theme::theme::Palette;

use super::composed::Level;
use super::nest::Nest;
use super::walk::Behind;
use super::{At, Spot, Stand, more};
use crate::painter::{Drawer, Hand, Painter};
use crate::places::{Added, Places};
use crate::stage::eid;

/// The add-on that arranges, and what its tree is drawn with.
pub struct Arranger<'a> {
    pub(crate) added: &'a Added,
    pub(crate) about: &'a About,
    /// The view the place is in, and the place.
    pub(crate) root: &'a Node,
    pub(crate) node: &'a Node,
    pub(crate) id: Id,
    pub(crate) palette: Palette,
    /// What lies around what is in the place.
    pub(crate) nest: Nest,
    pub(crate) place: Size,
    /// Its view is only painted.
    pub(crate) is_resting: bool,
}

/// Who arranges, for the time the tree is made.
pub(crate) struct Says<'a> {
    pub by: &'a Added,
    pub root: &'a Node,
    /// The region, or the [`Kind::Added`].
    pub node: &'a Node,
}

/// Those in a place as the add-on puts them (module doc).
pub(crate) struct Arranged {
    tree: Node,
    parts: Vec<Part>,
    others: Vec<Other>,
    /// Whose each of the app's tabs is; empty where there are none.
    tabs: Vec<String>,
    /// The address of the [`Kind::Added`] it stands at; `None` for a region, where it follows what
    /// is in that.
    stands_at: Option<usize>,
    /// The view's own parts whose tab is not picked.
    pub(super) behind: Behind,
    nest: Nest,
}

/// Somebody else in the place.
struct Other {
    name: String,
    added: Rc<Added>,
    about: About,
    shown: OnceCell<Shown>,
}

/// What somebody shows where they stand.
pub(crate) enum Shown {
    View(Rc<Level>),
    /// Too much stands here already.
    Refused(Rc<Added>),
    Nothing,
}

/// One that has something in the place: the view's own part at this place among them, or one of the
/// others.
#[derive(Clone, Copy)]
pub(crate) enum Who {
    Own(usize),
    Other(usize),
}

pub(crate) struct Part {
    pub who: Who,
    name: String,
    pub title: String,
    icon: Option<Icon>,
    /// The user finds it where the add-on put it.
    is_found: Cell<bool>,
}

/// Whom of a place the leaves of the tree that is drawn stand for.
#[derive(Clone, Copy)]
pub(crate) struct Guests<'a> {
    arranged: &'a Arranged,
    at: &'a At<'a>,
}

impl Arranged {
    /// Those of `others` that are there now, and the view's own parts, as `says` puts them in `ui` at
    /// the place `at`; `None` where nobody is there.
    pub fn of(
        ui: &Ui,
        places: &Places,
        (at, nest): (&At<'_>, &Nest),
        says: &Says<'_>,
        others: Vec<(Rc<Added>, About)>,
    ) -> Option<Self> {
        let is_in_area = says.node.kind == Kind::Added;
        let others = others.into_iter().map(|(added, about)| Other {
            name: format!("{}/{}", added.addon, added.contribution.id),
            added,
            about,
            shown: OnceCell::new(),
        });
        let mut own = Self {
            tree: Node::default(),
            parts: Vec::new(),
            others: others.collect(),
            tabs: Vec::new(),
            stands_at: is_in_area.then(|| std::ptr::from_ref(says.node).addr()),
            behind: Behind::default(),
            nest: nest.clone(),
        };
        let said = says.node.children.iter().find_map(|own| match &own.kind {
            Kind::Arranged(how) => Some((how, own)),
            _ => None,
        });
        let nothing_said = How::default();
        let (how, tree) =
            said.map_or((&nothing_said, None), |(how, own)| (how, own.children.first()));
        let parts = own.parts(places, at, says, how.how);
        let mut whole = match (how.how, tree) {
            (Arrange::Tabs, _) => {
                own.tabs(ui, places, at, (says, &parts), said.map(|(_, own)| own))
            }
            (Arrange::Fold, _) => folds(says, &parts),
            (_, Some(tree)) => put(tree, &how.known, (says, &parts)),
            (how_they_stand, None) => {
                let leaves = parts.iter().map(|part| titled(leaf(part, says), part, how.is_titled));
                let kind = match how_they_stand {
                    Arrange::Beside => {
                        Kind::Grid { columns: u16::try_from(parts.len()).unwrap_or(u16::MAX) }
                    }
                    Arrange::Grid(columns) => Kind::Grid { columns },
                    Arrange::Flow => Kind::Wrap,
                    _ if said.is_none() && at.side == super::Side::InLine => Kind::Row,
                    _ => Kind::Column,
                };
                Node { children: leaves.collect(), ..Node::from(kind) }
            }
        };
        if matches!(how.how, Arrange::Tabs | Arrange::Fold) {
            for other in &own.others {
                places.keeps(&other.added, &other.about);
            }
        }
        let is_the_apps = tree.is_none() || matches!(how.how, Arrange::Tabs | Arrange::Fold);
        for part in &parts {
            part.is_found.set(is_the_apps);
        }
        let is_there = whole.children.iter().any(|child| !child.kind.is_nothing());
        whole.look.gap = says.node.look.gap;
        // The conditions in it ask for what the whole view remembers.
        whole.look.lives.clone_from(&says.root.look.lives);
        own.tree = whole;
        own.parts = parts;
        (is_there || !own.parts.is_empty()).then_some(own)
    }

    /// Whether only a walk through it says what is there: it has parts of the view itself, or the
    /// add-on put them all as it likes.
    pub fn is_to_be_seen(&self) -> bool {
        self.parts.iter().any(|part| matches!(part.who, Who::Own(_)) || !part.is_found.get())
    }

    /// Those the user does not find where the add-on put them.
    pub fn left_out(&self) -> impl Iterator<Item = &Part> {
        self.parts.iter().filter(|part| !part.is_found.get())
    }

    /// The one of the others at `index`, what it is about, and what it shows at the place `at`.
    pub fn other(
        &self,
        places: &Places,
        at: &At<'_>,
        index: usize,
    ) -> Option<(&Rc<Added>, &About, &Shown)> {
        let own = self.others.get(index)?;
        Some((&own.added, &own.about, self.shown(places, at, own)))
    }

    /// Everybody who has something there now, the view's own parts first.
    fn parts(&self, places: &Places, at: &At<'_>, says: &Says<'_>, how: Arrange) -> Vec<Part> {
        let own = own_parts(says.node).enumerate().filter(|(_, own)| is_something(own));
        let own = own.map(|(index, own)| {
            let title = match &own.kind {
                Kind::Titled { title } => title.clone(),
                Kind::Original => more::area(at.spot.area),
                _ => called(says.by).to_owned(),
            };
            let (name, is_found) = (format!("#{index}"), Cell::default());
            Part { who: Who::Own(index), name, title, icon: None, is_found }
        });
        let others = self.others.iter().enumerate().filter(|(_, other)| match how {
            // Who is there is shown before anybody has said what.
            Arrange::Tabs | Arrange::Fold => places.may_show(&other.added, &other.about),
            _ => !matches!(self.shown(places, at, other), Shown::Nothing),
        });
        let others = others.map(|(index, other)| Part {
            who: Who::Other(index),
            name: other.name.clone(),
            title: called(&other.added).to_owned(),
            icon: other.added.contribution.icon.clone(),
            is_found: Cell::default(),
        });
        let mut all: Vec<Part> = own.chain(others).collect();
        // Two that are called the same say whose they are.
        let is_twice: Vec<bool> = all
            .iter()
            .map(|part| all.iter().filter(|own| own.title == part.title).count() > 1)
            .collect();
        for (part, _) in all.iter_mut().zip(is_twice).filter(|(_, is_twice)| *is_twice) {
            if let Who::Other(index) = part.who
                && let Some(other) = self.others.get(index)
                && part.title != other.added.addon_name
            {
                part.title = format!("{} \u{b7} {}", part.title, other.added.addon_name);
            }
        }
        all
    }

    /// The app's tabs over the one that is picked; one alone has none.
    fn tabs(
        &mut self,
        ui: &Ui,
        places: &Places,
        at: &At<'_>,
        (says, parts): (&Says<'_>, &[Part]),
        said: Option<&Node>,
    ) -> Node {
        let opened = said.and_then(|own| match &own.kind {
            Kind::Arranged(how) => how.open.clone(),
            _ => None,
        });
        let picked = ui.data_mut(|data| {
            let own = data.get_temp_mut_or_default::<PickedTab>(tab_id(at));
            if own.opened != opened {
                *own = PickedTab { opened: opened.clone(), picked: None };
            }
            own.picked.clone()
        });
        let place = |name: &String| parts.iter().position(|part| part.name == *name);
        let chosen = picked.as_ref().and_then(place).or_else(|| opened.as_ref().and_then(place));
        let last = || places.tab_of(at.spot.area).as_ref().and_then(place);
        let chosen = chosen.or_else(last).unwrap_or_default();
        let own = parts.get(chosen).map(|part| leaf(part, says));
        if parts.len() < 2 {
            return Node { children: own.into_iter().collect(), ..Node::from(Kind::Column) };
        }
        self.tabs = parts.iter().map(|part| part.name.clone()).collect();
        for part in parts.iter().enumerate().filter(|(at, _)| *at != chosen).map(|(_, own)| own) {
            if let Who::Own(index) = part.who {
                own_parts(says.node).nth(index).into_iter().for_each(|own| self.behind.holds(own));
            }
        }
        let choices = parts.iter().map(|part| Choice::from(part.title.as_str())).collect();
        let chosen = u32::try_from(chosen).unwrap_or_default();
        let on = said.map(|own| own.on.clone()).unwrap_or_default();
        let tabs = Node { on, ..Node::from(Kind::Tabs { choices, chosen }) };
        let children = std::iter::once(tabs).chain(own).collect();
        Node { children, ..Node::from(Kind::Column) }
    }

    fn shown<'s>(&'s self, places: &Places, at: &At<'_>, other: &'s Other) -> &'s Shown {
        other.shown.get_or_init(|| {
            let spot = Spot { about: &other.about, ..at.spot };
            let own = At { spot, nest: self.nest.clone(), ..*at };
            match Level::of(places, &own, &other.added, &self.nest) {
                None => Shown::Nothing,
                Some(level) if self.nest.takes(at.id, level.seen.size) => {
                    Shown::View(Rc::new(level))
                }
                Some(_) => Shown::Refused(Rc::clone(&other.added)),
            }
        })
    }

    /// Whether it stands at `node` of the view that is there instead of the area.
    pub fn stands_at(&self, node: &Node) -> bool {
        self.stands_at == Some(std::ptr::from_ref(node).addr())
    }

    /// Whether it follows what is in a region.
    pub const fn stands_beside(&self) -> bool {
        self.stands_at.is_none()
    }

    /// Whether `added` is one of those in it.
    pub fn has(&self, added: &Added) -> bool {
        let is_it = |own: &Added| {
            (&own.addon, &own.contribution.id) == (&added.addon, &added.contribution.id)
        };
        self.others.iter().any(|own| is_it(&own.added))
    }

    /// Does `then` with the hand on it, where `by` puts it at `at`; its view stands around `stand`.
    pub fn ask<'s, R>(
        &'s self,
        painter: &'s mut Painter<'_>,
        by: &Arranger<'_>,
        (at, stand): (&'s At<'s>, Option<Stand<'s>>),
        then: impl for<'d, 'p> FnOnce(&mut Drawer<'d, 'p>, (&'d Node, Id)) -> R,
    ) -> R {
        let guests = Some(Guests { arranged: self, at });
        let mut painter = Painter { guests, ..painter.standing(stand) };
        let own = (by.added, by.about, &self.tree);
        let mut d = Hand::view(&mut painter, own, (by.palette, by.id), by.nest.clone());
        d.stage.place = by.place;
        d.stage.rests(by.is_resting);
        then(&mut d, (&self.tree, by.id))
    }
}

impl<'a> Guests<'a> {
    pub const fn at(self) -> &'a At<'a> {
        self.at
    }

    /// What the one called `name` shows; it is asked when it is seen for the first time.
    pub fn shown(self, places: &Places, name: &str) -> Option<&'a Shown> {
        let other = self.arranged.others.iter().find(|own| own.name == name)?;
        Some(self.arranged.shown(places, self.at, other))
    }

    /// The user finds those that `node` is or has in it.
    pub fn finds(self, node: &Node) {
        if let Kind::Guest(name) = &node.kind {
            let part = self.arranged.parts.iter().find(|part| part.name == *name);
            if let Some(part) = part {
                part.is_found.set(true);
            }
        }
        node.children.iter().for_each(|child| self.finds(child));
    }

    /// Whether they stand where they have the room that is left: the tabs keep their place over one
    /// that scrolls.
    pub const fn fill(self) -> bool {
        self.at.fills && !self.arranged.tabs.is_empty() && !self.arranged.stands_beside()
    }

    /// The user picked the tab `now` at `node`: whose that is, where the tabs are the app's.
    pub fn picks(
        self,
        ui: &Ui,
        places: &Places,
        (node, now): (&Node, usize),
    ) -> Option<&'a String> {
        let is_it = |own: &&Node| std::ptr::eq(*own, node);
        let name = self.arranged.tabs.get(now)?;
        self.arranged.tree.children.first().filter(is_it)?;
        ui.data_mut(|data| {
            let own = data.get_temp_mut_or_default::<PickedTab>(tab_id(self.at));
            own.picked = Some(name.clone());
        });
        places.picks_tab(self.at.spot.area, name);
        ui.ctx().request_repaint();
        Some(name)
    }
}

/// Which tab stands open in a place, each by whose it is.
#[derive(Clone, Default)]
struct PickedTab {
    /// The one the add-on said last.
    opened: Option<String>,
    /// The one the user picked since.
    picked: Option<String>,
}

fn tab_id(at: &At<'_>) -> egui::Id {
    eid(at.id.with("tab"))
}

/// The add-on's own `tree`, which was made for those it `known`: with everybody who is there, each
/// once, and below it those it did not know.
fn put(tree: &Node, known: &[String], (says, parts): (&Says<'_>, &[Part])) -> Node {
    let mut rest: Vec<&Part> = parts.iter().collect();
    let mut tree = tree.clone();
    settle(&mut tree, &mut |node, name| {
        let Some(at) = rest.iter().position(|part| part.name == name) else { return false };
        let own = leaf(rest.remove(at), says);
        node.children = own.children;
        if node.key.is_empty() {
            node.key = own.key;
        }
        true
    });
    rest.retain(|part| !known.contains(&part.name));
    let new = rest.into_iter().map(|part| leaf(part, says));
    Node { children: std::iter::once(tree).chain(new).collect(), ..Node::from(Kind::Column) }
}

/// The view's own parts at the place `node`, where that stands in an area. What is in a region
/// stands before them all by itself.
pub(super) fn own_parts(node: &Node) -> impl Iterator<Item = &Node> {
    let is_in_area = node.kind == Kind::Added;
    let all = node.children.iter().filter(|own| !matches!(own.kind, Kind::Arranged(_)));
    all.filter(move |_| is_in_area)
}

fn is_something(own: &Node) -> bool {
    match &own.kind {
        Kind::Titled { .. } => own.children.iter().any(is_something),
        kind => !kind.is_nothing(),
    }
}

/// What the user knows a contribution by.
fn called(added: &Added) -> &str {
    let title = added.contribution.title.as_str();
    if title.is_empty() { &added.addon_name } else { title }
}

/// Where somebody goes.
fn leaf(part: &Part, says: &Says<'_>) -> Node {
    let own = match part.who {
        Who::Own(index) => own_parts(says.node).nth(index).cloned(),
        Who::Other(_) => None,
    };
    let kind = Kind::Guest(part.name.clone());
    Node { key: part.name.clone(), children: own.into_iter().collect(), ..Node::from(kind) }
}

/// Each behind a line with its title.
fn folds(says: &Says<'_>, parts: &[Part]) -> Node {
    let line = |part: &Part| {
        let kind = Kind::Item {
            label: part.title.clone(),
            icon: part.icon.clone(),
            trailing: String::new(),
            starts_closed: true,
        };
        Node { key: part.name.clone(), children: vec![leaf(part, says)], ..Node::from(kind) }
    };
    Node { children: parts.iter().map(line).collect(), ..Node::from(Kind::Column) }
}

fn titled(own: Node, part: &Part, is_titled: bool) -> Node {
    if !is_titled {
        return own;
    }
    let kind = Kind::Section { title: part.title.clone() };
    Node { key: part.name.clone(), children: vec![own], ..Node::from(kind) }
}

/// Has `put` fill every leaf in `node`, and takes out what stands around those alone that are not
/// there; it says whether one is. Whether anybody is left in it, `None` where nobody goes.
fn settle(node: &mut Node, put: &mut impl FnMut(&mut Node, &str) -> bool) -> Option<bool> {
    let is_left = if let Kind::Guest(name) = &node.kind {
        let name = name.clone();
        Some(put(node, &name))
    } else {
        let each = node.children.iter_mut().filter_map(|child| settle(child, put));
        each.reduce(|one, other| one | other)
    };
    if is_left == Some(false) {
        // Its place stays, for the ids of those beside it.
        node.kind = Kind::Nothing;
    }
    is_left
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Node {
        Kind::Guest(name.to_owned()).into()
    }

    fn column(children: Vec<Node>) -> Node {
        Node { children, ..Node::from(Kind::Column) }
    }

    fn heading(text: &str) -> Node {
        Kind::Section { title: text.to_owned() }.into()
    }

    #[test]
    fn what_stands_around_somebody_alone_goes_with_them_and_the_rest_keeps_its_place() {
        let one = |name: &str| column(vec![heading(name), named(name)]);
        let mut tree = column(vec![heading("All"), one("notes"), one("tips")]);
        let is_left = settle(&mut tree, &mut |_, name| name == "tips");
        assert_eq!(is_left, Some(true));
        assert!(!tree.kind.is_nothing());
        let there = |own: &Node| !own.kind.is_nothing();
        assert_eq!(tree.children.iter().map(there).collect::<Vec<_>>(), [true, false, true]);

        let is_left = settle(&mut tree, &mut |_, _| false);
        assert_eq!((is_left, tree.kind.is_nothing()), (Some(false), true), "nobody is there");
        assert_eq!(settle(&mut heading("Own"), &mut |_, _| false), None);
    }
}
