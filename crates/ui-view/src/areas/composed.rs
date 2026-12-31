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
//!   and that is what the user reads and gets, or why it is not shown.
//! - **Who stands beside what is there** follows it, one below the other, unless the add-on whose
//!   place it is, or the one that shows it its own way, puts them elsewhere ([`Arranged`]).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::area::is_inside;
use backspin_contract::link::About;
use backspin_contract::place::Content;
use backspin_contract::view::{Kind, Node};
use bsp_view::Size;
use egui::Ui;

use super::arranged::{Arranged, Arranger, Says, Shown, Who, own_parts};
use super::nest::Nest;
use super::walk::There;
use super::{At, Spot, Subject, Surface, more, region};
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

    /// The same with nothing but this `part` of its view, which remembers what the whole does.
    fn with(&self, mut part: Node) -> Self {
        if let Some(root) = self.node() {
            part.look.lives.clone_from(&root.look.lives);
        }
        let has_original = part.holds_original();
        let (added, nest) = (Rc::clone(&self.added), self.nest.clone());
        let Seen { about, size, since, .. } = &self.seen;
        let content = Arc::new(Content::View(part));
        let seen = Seen { content, about: about.clone(), size: *size, since: *since };
        Self { added, seen, nest, has_original, put: RefCell::default() }
    }
}

/// Something in an area that a replacement shows nowhere: what other add-ons have there, and a part
/// of its own that it leaves out.
pub(crate) struct LeftOut {
    pub added: Rc<Added>,
    /// What the user knows it by.
    pub title: String,
    /// The area it stands in, and what it is about there.
    pub area: String,
    pub subject: Subject,
    /// Which of the replacement's own parts it is.
    pub part: Option<usize>,
    pub opens: Opens,
}

impl LeftOut {
    /// What `added` has in an area.
    fn of(added: &Rc<Added>, spot: Spot<'_>, opens: Opens) -> Self {
        let (title, area) = (added.contribution.title.clone(), spot.area.to_owned());
        Self { added: Rc::clone(added), title, area, subject: spot.subject(), part: None, opens }
    }
}

/// Where the user sees something that was left out.
pub(crate) enum Opens {
    /// Its view.
    Itself(Rc<Level>),
    /// The part of the replacement, around what the whole of it stands instead of.
    Part(Rc<Level>),
    /// Nowhere: too much stands here already.
    Refused,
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
            if let Some(all) = &own.arranged {
                There::nothing(surface, area).goes_on(ui, painter, (at, all), &by, width);
            }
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
        own.finds_the_rest(places, at);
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
        let mut there = There::of(ui, painter, surface, (at, &level), width);
        if !around.takes(at.id, level.seen.size) {
            return around.is_back_at(before);
        }
        let mut nest = around.deeper(level.seen.size.levels);
        let place = level.node().and_then(|root| Some((root, added_in(root)?, there.added?)));
        let mut all = None;
        if let Some((root, node, wide)) = place {
            let held = surface.held(area).into_iter();
            let held = held.filter(|own| own.seen_in == SeenIn::Itself);
            let whom = others.iter().cloned().chain(held.map(|own| (own.added, own.about)));
            let says = Says { by: &level.added, root, node };
            all = Arranged::of(ui, places, (at, &nest), &says, places.in_order(whom.collect()));
            if let Some(all) = &all {
                let by = arranger((at, &level), &says, &nest, width);
                there.goes_on(ui, painter, (at, all), &by, wide);
            }
        }
        if !there.is_something() {
            return around.is_back_at(before);
        }
        if there.added.is_some() {
            places.moves(area);
            nest = nest.moved(area);
            others.clear();
        } else {
            places.stays(area);
        }
        self.nest = nest;
        let level = Level { has_original: there.has_original, ..level };
        // A part of its own that it leaves out is found with all that is in it.
        let parts = all.iter().flat_map(Arranged::left_out);
        for part in parts.filter_map(|part| own_part(&level, part.who)) {
            there.behind.holds(part);
        }
        if !(there.has_original || there.behind.has_original) {
            let apart = At { nest: around.over(), ..*at };
            let areas = [there.areas, there.behind.areas].concat();
            let among = all.as_ref();
            self.left_out = left_out(ui, painter, surface, (&apart, &level, among), &areas);
        }
        self.arranged = all;
        self.instead = Some(level);
    }

    /// Those whom the user does not find where the add-on that arranges them put them are behind
    /// "More", as they were found out for the place.
    fn finds_the_rest(&mut self, places: &Places, at: &At<'_>) {
        let spot = at.spot;
        let Some(arranged) = &self.arranged else { return };
        for part in arranged.left_out() {
            let (added, about, opens) = match part.who {
                Who::Other(index) => {
                    let Some((added, about, shown)) = arranged.other(places, at, index) else {
                        continue;
                    };
                    let opens = match shown {
                        Shown::View(level) => Opens::Itself(Rc::clone(level)),
                        Shown::Refused(_) => Opens::Refused,
                        Shown::Nothing => continue,
                    };
                    (added, about, opens)
                }
                Who::Own(_) => {
                    let Some(level) = &self.instead else { continue };
                    let Some(own) = own_part(level, part.who).cloned() else { continue };
                    (&level.added, level.about(), Opens::Part(Rc::new(level.with(own))))
                }
            };
            self.left_out.push(LeftOut {
                added: Rc::clone(added),
                title: part.title.clone(),
                area: spot.area.to_owned(),
                subject: Spot { about, ..spot }.subject(),
                part: if let Who::Own(index) = part.who { Some(index) } else { None },
                opens,
            });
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

/// How the view of `level` draws what it makes of the others, where it stands at a place that is
/// `width` wide.
fn arranger<'l>(
    (at, level): (&At<'_>, &'l Level),
    says: &Says<'l>,
    nest: &Nest,
    width: f32,
) -> Arranger<'l> {
    let (root, node) = (says.root, says.node);
    let own = at.id_of(level);
    Arranger {
        added: &level.added,
        about: level.about(),
        root,
        node,
        id: region::id_in((root, own), node).unwrap_or(own),
        palette: at.now.palette,
        nest: nest.clone(),
        place: Size::new(width, f32::INFINITY),
        is_resting: level.is_resting(),
    }
}

/// The part of the view of `level` that stands among the others.
fn own_part(level: &Level, who: Who) -> Option<&Node> {
    let Who::Own(index) = who else { return None };
    own_parts(added_in(level.node()?)?).nth(index)
}

/// The first [`Kind::Added`] in a view.
fn added_in(node: &Node) -> Option<&Node> {
    if node.kind == Kind::Added { Some(node) } else { node.children.iter().find_map(added_in) }
}

/// What the replacement `level` put nowhere and somebody else stands in; it puts these `areas`
/// somewhere, and those `among` whom it has the others of the area itself. All of it is what the user
/// would see there.
fn left_out(
    ui: &Ui,
    painter: &mut Painter<'_>,
    surface: &dyn Surface,
    (at, level, among): (&At<'_>, &Level, Option<&Arranged>),
    areas: &[String],
) -> Vec<LeftOut> {
    let places = painter.places;
    let is_put = |name: &str| areas.iter().any(|own| own == name || is_inside(name, own));
    let is_other = |added: &Added| added.addon != level.added.addon;
    let by_an_older_way = |spot: Spot<'_>| -> Vec<LeftOut> {
        let area = spot.area;
        // Whoever arranges them asks them, or lets them wait behind a tab.
        let is_there =
            |own: &Added| area == at.spot.area && among.is_some_and(|among| among.has(own));
        let held = surface.held(area).into_iter();
        let held = held.filter(|own| is_other(&own.added) && !is_there(&own.added));
        let left_out = |own: Held| {
            let Held { added, about, seen_in } = own;
            let spot = Spot { about: &about, ..spot };
            let opens = match seen_in {
                SeenIn::Apps => Opens::Apps,
                SeenIn::Itself => {
                    let at = At::lies_in(at, spot);
                    Opens::Itself(Rc::new(Level::of(places, &at, &added, &at.nest)?))
                }
            };
            Some(LeftOut::of(&added, spot, opens))
        };
        held.filter_map(left_out).collect()
    };
    // What stands in the area itself by an older way is gone with it too.
    let mut left = by_an_older_way(at.spot);
    for name in surface.areas(at.spot.area) {
        if is_put(&name) {
            continue;
        }
        let (about, game) = surface.about(&name).unwrap_or_else(|| at.spot.subject());
        let spot = Spot { area: &name, about: &about, game: game.as_deref() };
        left.extend(by_an_older_way(spot));
        let Some(here) = places.here(&name) else { continue };
        let at = At::lies_in(at, spot);
        let all = Composition::of(ui, painter, surface, (&at, &here), more::width(ui));
        let in_it = all.around.iter().chain(&all.instead);
        let in_it = in_it.map(|own| (&own.added, Opens::Area(Rc::clone(&all))));
        let beside = all.beside.iter().map(|(added, shown)| match shown {
            Ok(level) => (added, Opens::Itself(Rc::clone(level))),
            Err(_) => (added, Opens::Refused),
        });
        let in_it = in_it.chain(beside).filter(|(added, _)| is_other(added));
        left.extend(in_it.map(|(added, opens)| LeftOut::of(added, spot, opens)));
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
