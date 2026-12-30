//! Who is in an area in this frame, and what each of them shows there.
//!
//! It is found out once a frame for each place an area stands in and each width it is asked at, and
//! everything reads that one answer: the layout, the drawing, the keys, "More", and a page that looks
//! different around it. So no two of them can see somebody else there, and nothing is counted or
//! asked for twice.
//!
//! - **Only what applies here is asked**: what is for another game, and a replacement the user did
//!   not pick for this one, never hears of the clip.
//! - **What a view would make disappear decides about it.** One around something in which that is
//!   not there now, and one instead of it that shows nothing at all, are not there themselves. That
//!   is known once the regions in it are filled ([`There`]): the original may stand in one that
//!   somebody replaced.
//! - **"More" opens what was found out for it**: what is left out is composed as if it stood there,
//!   and that is what the user reads and gets.
//! - **Who stands beside what is there** follows it, one below the other, unless the add-on whose
//!   place it is, or the one that shows it its own way, puts them elsewhere ([`Arranged`]).

use std::cell::RefCell;
use std::rc::Rc;

use backspin_contract::area::is_inside;
use backspin_contract::link::About;
use backspin_contract::place::Content;
use backspin_contract::view::{Kind, Node};
use egui::Ui;

use super::arranged::{Arranged, Says};
use super::nest::Nest;
use super::walk::There;
use super::{At, Spot, Surface, more};
use crate::limits::Refused;
use crate::painter::Painter;
use crate::places::{Added, Here, Places, Seen, Standing};

/// The view of an add-on in an area.
pub(crate) struct Level {
    pub added: Rc<Added>,
    pub seen: Seen,
    /// What lies around it.
    pub nest: Nest,
    /// Whether what it stands around is in it now.
    pub has_original: bool,
    /// The areas that were drawn in it in this frame, and an empty one for its original.
    pub put: RefCell<Vec<String>>,
}

impl Level {
    /// What `added` shows at `at` now, inside `nest`.
    pub fn of(places: &Places, at: &At<'_>, added: &Rc<Added>, nest: &Nest) -> Option<Self> {
        let (root, now) = (nest.root(), at.now.time);
        let standing = Standing { id: at.id, root, about: at.spot.about, now };
        let seen = places.stands_now(added, &standing)?;
        view(&seen.content)?;
        let (added, nest) = (Rc::clone(added), nest.clone());
        Some(Self { added, seen, nest, has_original: false, put: RefCell::default() })
    }

    /// Whether the area `name` stands in it now for the first time: each does once.
    pub fn puts(&self, name: &str) -> bool {
        let mut put = self.put.borrow_mut();
        let is_first = !put.iter().any(|own| own == name);
        if is_first {
            put.push(name.to_owned());
        }
        is_first
    }

    pub fn node(&self) -> Option<&Node> {
        view(&self.seen.content)
    }

    pub const fn about(&self) -> &About {
        &self.seen.about
    }

    pub const fn is_resting(&self) -> bool {
        self.seen.since.is_some()
    }
}

/// Something other add-ons have in an area that a replacement put nowhere.
pub(crate) struct LeftOut {
    pub added: Rc<Added>,
    /// The area it stands in, and what it is about there.
    pub area: String,
    pub about: About,
    pub opens: Opens,
}

/// Where the user sees something that was left out.
pub(crate) enum Opens {
    /// Its view.
    Itself(Rc<Level>),
    /// Its area, with everybody who stands there.
    Area(Rc<Composition>),
    /// The app's own area, as the app draws it.
    Apps,
}

/// Where the user sees something that stands in an area by an older way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeenIn {
    /// It is a view of its own.
    Itself,
    /// In the app's own area, as the app draws it.
    Apps,
}

/// Something of an add-on that stands in one of the app's own parts by an older way than an area:
/// its marks on the timeline, a panel, a part of the details.
pub struct Held {
    pub added: Rc<Added>,
    pub about: About,
    pub seen_in: SeenIn,
}

/// One that stands beside what is in an area: its view, or why that is not shown.
pub(crate) type Neighbour = (Rc<Added>, Result<Rc<Level>, Refused>);

/// Everybody in an area, as they stand in this frame (module doc).
#[derive(Default)]
pub(crate) struct Composition {
    /// What it was made for.
    about: About,
    game: Option<String>,
    /// The outermost first.
    pub around: Vec<Level>,
    pub instead: Option<Level>,
    /// None where the add-on whose place it is arranges them.
    pub beside: Vec<Neighbour>,
    pub arranged: Option<Arranged>,
    pub left_out: Vec<LeftOut>,
    /// What lies around what was there before all add-ons.
    pub nest: Nest,
    /// The heights that were asked for, each by its step and its width.
    heights: RefCell<Vec<(usize, u32, f32)>>,
}

impl Composition {
    /// The one of this frame at `at`, where that is `width` wide.
    pub fn of(
        ui: &Ui,
        painter: &mut Painter<'_>,
        surface: &dyn Surface,
        (at, here): (&At<'_>, &Here),
        width: f32,
    ) -> Rc<Self> {
        let held = painter.places.composition(at.id, width);
        if let Some(own) = held.filter(|own| own.is_for(&at.spot)) {
            return own;
        }
        let own = Rc::new(Self::make(ui, painter, surface, (at, here), width));
        painter.places.compose(at.id, width, Rc::clone(&own));
        own
    }

    fn is_for(&self, spot: &Spot<'_>) -> bool {
        self.about == *spot.about && self.game.as_deref() == spot.game
    }

    fn make(
        ui: &Ui,
        painter: &mut Painter<'_>,
        surface: &dyn Surface,
        (at, here): (&At<'_>, &Here),
        width: f32,
    ) -> Self {
        let Spot { area, about, game } = at.spot;
        let places = painter.places;
        let fits = |added: &&Rc<Added>| is_for(added, game);
        let mut own = Self {
            about: about.clone(),
            game: game.map(str::to_owned),
            nest: at.nest.clone(),
            ..Self::default()
        };
        let Some(mut nest) = at.nest.enter(area) else {
            let refused = here.beside.iter().filter(fits);
            own.beside = refused.map(|added| (Rc::clone(added), Err(Refused::Large))).collect();
            return own;
        };
        nest.starts(at.id);
        for added in here.around.iter().rev().filter(fits) {
            let Some(level) = Level::of(places, at, added, &nest) else { continue };
            let before = nest.taken();
            let there = There::of(ui, painter, surface, (at, &level), width);
            if there.has_original && nest.takes(at.id, level.seen.size) {
                nest = nest.deeper(level.seen.size.levels);
                own.around.push(Level { has_original: true, ..level });
            } else {
                nest.is_back_at(before);
            }
        }
        own.nest = nest.clone();
        let others = here.beside.iter().filter(fits);
        let mut others: Vec<_> = others.map(|added| (Rc::clone(added), about.clone())).collect();
        // One the user picked for this game goes before one for all, also while it is not there.
        let picked = here.instead.iter().filter(fits);
        let picked = picked.min_by_key(|added| added.contribution.game.is_none());
        if let Some(level) = picked.and_then(|added| Level::of(places, at, added, &nest)) {
            own.replace(ui, painter, surface, (at, level, width), &mut others);
        }
        if let Some(by) = surface.arranger(area).filter(|_| !others.is_empty()) {
            let says = Says { by: by.added, root: by.root, node: by.node };
            own.arranged =
                Arranged::of(ui, places, (at, &nest), &says, std::mem::take(&mut others));
        }
        own.beside = others
            .into_iter()
            .filter_map(|(added, _)| {
                let level = Level::of(places, at, &added, &nest)?;
                let has_room = nest.takes(at.id, level.seen.size);
                let shown = if has_room { Ok(Rc::new(level)) } else { Err(Refused::Large) };
                Some((added, shown))
            })
            .collect();
        own.finds_the_rest(places, &At { nest: nest.over(), ..*at });
        own
    }

    /// What `level` shows stands there instead, if that is anything; where it has a place for them,
    /// the `others` stand in it and not beside it.
    fn replace(
        &mut self,
        ui: &Ui,
        painter: &mut Painter<'_>,
        surface: &dyn Surface,
        (at, level, width): (&At<'_>, Level, f32),
        others: &mut Vec<(Rc<Added>, About)>,
    ) {
        let (places, area) = (painter.places, at.spot.area);
        let around = self.nest.clone();
        let before = around.taken();
        let there = There::of(ui, painter, surface, (at, &level), width);
        if !around.takes(at.id, level.seen.size) {
            return around.is_back_at(before);
        }
        let mut nest = around.deeper(level.seen.size.levels);
        if there.has_added {
            let held = surface.held(area).into_iter();
            let held = held.filter(|own| own.seen_in == SeenIn::Itself);
            let all = others.iter().cloned().chain(held.map(|own| (own.added, own.about)));
            self.arranged = arranged(ui, places, (at, &nest), &level, all.collect());
        }
        if !there.is_something() && self.arranged.is_none() {
            return around.is_back_at(before);
        }
        if there.has_added {
            places.moves(area);
            nest = nest.moved(area);
            others.clear();
        }
        if !there.has_original {
            let apart = At { nest: around.over(), ..*at };
            let mut left = left_out(ui, painter, surface, (&apart, &level), &there.areas);
            let is_there = |added: &Added| self.arranged.as_ref().is_some_and(|all| all.has(added));
            left.retain(|own| own.area != area || !is_there(&own.added));
            self.left_out = left;
        }
        self.nest = nest;
        self.instead = Some(Level { has_original: there.has_original, ..level });
    }

    /// Those whom the one who arranges them knows and put nowhere are found behind "More".
    fn finds_the_rest(&mut self, places: &Places, at: &At<'_>) {
        let area = at.spot.area;
        for (added, about) in self.arranged.iter().flat_map(|own| &own.left_out) {
            let at = at.leaves_out(area, about);
            let Some(level) = Level::of(places, &at, added, &at.nest) else { continue };
            let (added, area, about) = (Rc::clone(added), area.to_owned(), about.clone());
            let opens = Opens::Itself(Rc::new(level));
            self.left_out.push(LeftOut { added, area, about, opens });
        }
    }

    /// Whether somebody stands beside what is there.
    pub fn has_beside(&self) -> bool {
        !self.beside.is_empty() || self.arranged.as_ref().is_some_and(Arranged::stands_beside)
    }

    /// The height of a step at a width, which `ask` says the first time that what is in it
    /// `is_known`.
    pub fn height(
        &self,
        (step, width): (usize, f32),
        is_known: bool,
        ask: impl FnOnce() -> f32,
    ) -> f32 {
        let key = (step, width.to_bits());
        let held = self.heights.borrow().iter().find(|own| (own.0, own.1) == key).map(|own| own.2);
        held.unwrap_or_else(|| {
            let high = ask();
            if is_known {
                self.heights.borrow_mut().push((key.0, key.1, high));
            }
            high
        })
    }
}

/// The others at the `Kind::Added` of `level`.
fn arranged(
    ui: &Ui,
    places: &Places,
    at: (&At<'_>, &Nest),
    level: &Level,
    others: Vec<(Rc<Added>, About)>,
) -> Option<Arranged> {
    let root = level.node()?;
    let says = Says { by: &level.added, root, node: added_in(root)? };
    Arranged::of(ui, places, at, &says, places.in_order(others))
}

/// The first [`Kind::Added`] in a view.
fn added_in(node: &Node) -> Option<&Node> {
    if node.kind == Kind::Added { Some(node) } else { node.children.iter().find_map(added_in) }
}

/// What the replacement `level` put nowhere and somebody else stands in; it puts these `areas`
/// somewhere. All of it is what the user would see there.
fn left_out(
    ui: &Ui,
    painter: &mut Painter<'_>,
    surface: &dyn Surface,
    (at, level): (&At<'_>, &Level),
    areas: &[String],
) -> Vec<LeftOut> {
    let places = painter.places;
    let is_put = |name: &str| areas.iter().any(|own| own == name || is_inside(name, own));
    let is_other = |added: &Added| added.addon != level.added.addon;
    let by_an_older_way = |area: &str| -> Vec<LeftOut> {
        let held = surface.held(area).into_iter().filter(|own| is_other(&own.added));
        let left_out = |own: Held| {
            let Held { added, about, seen_in } = own;
            let opens = match seen_in {
                SeenIn::Apps => Opens::Apps,
                SeenIn::Itself => {
                    let at = at.leaves_out(area, &about);
                    Opens::Itself(Rc::new(Level::of(places, &at, &added, &at.nest)?))
                }
            };
            Some(LeftOut { added, area: area.to_owned(), about, opens })
        };
        held.filter_map(left_out).collect()
    };
    // What stands in the area itself by an older way is gone with it too.
    let mut left = by_an_older_way(at.spot.area);
    for name in surface.areas(at.spot.area) {
        if is_put(&name) {
            continue;
        }
        left.extend(by_an_older_way(&name));
        let Some(here) = places.here(&name) else { continue };
        let about = surface.about(&name).unwrap_or_else(|| at.spot.about.clone());
        let at = at.leaves_out(&name, &about);
        let all = Composition::of(ui, painter, surface, (&at, &here), more::width(ui));
        let in_it = all.around.iter().chain(&all.instead);
        let in_it = in_it.map(|own| (&own.added, Opens::Area(Rc::clone(&all))));
        let beside = all.beside.iter().filter_map(|(added, shown)| {
            shown.as_ref().ok().map(|level| (added, Opens::Itself(Rc::clone(level))))
        });
        for (added, opens) in in_it.chain(beside).filter(|(added, _)| is_other(added)) {
            let (added, area, about) = (Rc::clone(added), name.clone(), about.clone());
            left.push(LeftOut { added, area, about, opens });
        }
    }
    left
}

/// Whether something for one game is there for this one.
pub(crate) fn is_for(added: &Added, game: Option<&str>) -> bool {
    added.contribution.game.as_deref().is_none_or(|own| Some(own) == game)
}

/// What is to be drawn of it, where that is anything.
pub(super) fn view(content: &Content) -> Option<&Node> {
    match content {
        Content::View(node) if !node.kind.is_nothing() => Some(node),
        _ => None,
    }
}
