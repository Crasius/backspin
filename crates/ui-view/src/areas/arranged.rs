//! How those who stand in a place stand to each other, where the add-on whose place it is says so:
//! in a region it opens (`Kind::Arranged`), or in what it shows instead of an area (`Kind::Added`).
//!
//! It becomes a tree of nodes with a `Kind::Guest` where each of them goes, once a frame with the
//! rest of the composition ([`super::composed`]), and that is drawn as every other tree is, in the
//! look of the add-on that arranges.
//!
//! - **The app's own ways** ([`Arrange`]) are laid out here, at once, without a word of the add-on.
//!   Its own tree was made for those it knew. Whom it did not know stands below that tree until it
//!   has answered, and whom it knew and put nowhere is found behind "More".
//! - **Only what is there has a place.** What the add-on puts around some alone goes with the last
//!   of them. With tabs and folds, which show who is there before anybody has said what,
//!   a contribution says that itself (`.when(..)`).
//! - **A tab that is not picked is not asked.** What it knew stays while its place stands
//!   ([`Places::keeps`]). The user's pick holds for the place, and is where the next place of that
//!   name begins.
//! - The view's own parts in an area come first, each as the view says it. They are copied into the
//!   tree, so all that is in them, what the view stands around too, works there as anywhere in it.

use std::cell::OnceCell;
use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::view::{Arrange, Arranged as How, Choice, Icon, Kind, Node};
use bsp_view::{Id, Size};
use egui::Ui;
use ui_theme::theme::Palette;

use super::composed::Level;
use super::nest::Nest;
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
    others: Vec<Other>,
    /// Whose each of the app's tabs is; empty where there are none.
    tabs: Vec<String>,
    /// The address of the [`Kind::Added`] it stands at; `None` for a region, where it follows what
    /// is in that.
    stands_at: Option<usize>,
    /// Whom the add-on knew and put nowhere.
    pub left_out: Vec<(Rc<Added>, About)>,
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
enum Who {
    Own(usize),
    Other(usize),
}

struct Part {
    who: Who,
    name: String,
    title: String,
    icon: Option<Icon>,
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
            others: others.collect(),
            tabs: Vec::new(),
            stands_at: is_in_area.then(|| std::ptr::from_ref(says.node).addr()),
            left_out: Vec::new(),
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
            (Arrange::Tabs, _) => own.tabs(ui, places, at, (says, &parts)),
            (Arrange::Fold, _) => folds(says, &parts),
            (_, Some(tree)) => own.put(tree, &how.known, (says, &parts)),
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
        let is_there = whole.children.iter().any(|child| !child.kind.is_nothing());
        whole.look.gap = says.node.look.gap;
        // The conditions in it ask for what the whole view remembers.
        whole.look.lives.clone_from(&says.root.look.lives);
        own.tree = whole;
        (is_there || !own.left_out.is_empty()).then_some(own)
    }

    /// Everybody who has something there now, the view's own parts first.
    fn parts(&self, places: &Places, at: &At<'_>, says: &Says<'_>, how: Arrange) -> Vec<Part> {
        let own = own_parts(says).enumerate().filter(|(_, own)| is_something(own));
        let own = own.map(|(index, own)| {
            let title = match &own.kind {
                Kind::Titled { title } => title.clone(),
                Kind::Original => more::area(at.spot.area),
                _ => called(says.by).to_owned(),
            };
            Part { who: Who::Own(index), name: format!("#{index}"), title, icon: None }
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
    ) -> Node {
        let picked = ui.data(|data| data.get_temp::<String>(tab_id(at)));
        let picked = picked.or_else(|| places.tab_of(at.spot.area));
        let chosen = parts.iter().position(|part| Some(&part.name) == picked.as_ref());
        let chosen = chosen.unwrap_or_default();
        let own = parts.get(chosen).map(|part| leaf(part, says));
        if parts.len() < 2 {
            return Node { children: own.into_iter().collect(), ..Node::from(Kind::Column) };
        }
        self.tabs = parts.iter().map(|part| part.name.clone()).collect();
        let choices = parts.iter().map(|part| Choice::from(part.title.as_str())).collect();
        let chosen = u32::try_from(chosen).unwrap_or_default();
        let tabs = Node::from(Kind::Tabs { choices, chosen });
        let children = std::iter::once(tabs).chain(own).collect();
        Node { children, ..Node::from(Kind::Column) }
    }

    /// The add-on's own `tree`, which was made for those it `known`: with everybody who is there,
    /// each once, and below it those it did not know.
    fn put(&mut self, tree: &Node, known: &[String], (says, parts): (&Says<'_>, &[Part])) -> Node {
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
        let (left_out, new): (Vec<&Part>, Vec<&Part>) =
            rest.into_iter().partition(|part| known.contains(&part.name));
        let others = left_out.into_iter().filter_map(|part| match part.who {
            Who::Other(index) => self.others.get(index),
            Who::Own(_) => None,
        });
        self.left_out =
            others.map(|other| (Rc::clone(&other.added), other.about.clone())).collect();
        let new = new.into_iter().map(|part| leaf(part, says));
        Node { children: std::iter::once(tree).chain(new).collect(), ..Node::from(Kind::Column) }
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

    /// Whether they stand where they have the room that is left: the tabs keep their place over one
    /// that scrolls.
    pub const fn fill(self) -> bool {
        self.at.fills && !self.arranged.tabs.is_empty() && !self.arranged.stands_beside()
    }

    /// The user picked the tab `now` at `node`; whether that is one of the app's.
    pub fn picks(self, ui: &Ui, places: &Places, (node, now): (&Node, usize)) -> bool {
        let is_it = |own: &Node| std::ptr::eq(own, node);
        let Some(name) = self.arranged.tabs.get(now) else { return false };
        if !self.arranged.tree.children.first().is_some_and(is_it) {
            return false;
        }
        ui.data_mut(|data| data.insert_temp(tab_id(self.at), name.clone()));
        places.picks_tab(self.at.spot.area, name);
        ui.ctx().request_repaint();
        true
    }
}

fn tab_id(at: &At<'_>) -> egui::Id {
    eid(at.id.with("tab"))
}

/// The view's own parts, in what stands instead of an area.
fn own_parts<'a>(says: &Says<'a>) -> impl Iterator<Item = &'a Node> + use<'a> {
    let all = says.node.children.iter().filter(|own| !matches!(own.kind, Kind::Arranged(_)));
    // What is in a region stands before them all by itself.
    all.filter({
        let is_in_area = says.node.kind == Kind::Added;
        move |_| is_in_area
    })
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
        Who::Own(index) => own_parts(says).nth(index).cloned(),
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
