//! Who is in an area in this frame, and what each of them shows there.
//!
//! It is found out once a frame for each place an area stands in, and everything reads that one
//! answer: the layout, the drawing, the keys, "More", and a page that looks different around it. So
//! no two of them can see somebody else there, and nothing is counted or asked for twice.
//!
//! - **Only what applies here is asked**: what is for another game, and a replacement the user did
//!   not pick for this one, never hears of the clip.
//! - **What a view would make disappear decides about it.** One around something in which that is
//!   not there now, and one instead of it that shows nothing at all, are not there themselves.

use std::cell::RefCell;
use std::rc::Rc;

use backspin_contract::area::is_inside;
use backspin_contract::link::About;
use backspin_contract::place::Content;
use backspin_contract::view::{Kind, Node};
use egui::Ui;

use super::nest::Nest;
use super::{At, Spot, Surface, ask_view};
use crate::limits::Refused;
use crate::painter::Painter;
use crate::places::{Added, Here, Places, Seen, Standing};

/// The view of an add-on in an area.
pub(crate) struct Level {
    pub added: Rc<Added>,
    pub seen: Seen,
    /// What lies around it.
    pub nest: Nest,
}

impl Level {
    /// What `added` shows at `at` now, inside `nest`.
    fn of(places: &Places, at: &At<'_>, added: &Rc<Added>, nest: &Nest) -> Option<Self> {
        let root = nest.root().map(|own| own.area.as_str());
        let standing = Standing { id: at.id, root, about: at.spot.about, now: at.now.time };
        let seen = places.stands_now(added, &standing)?;
        view(&seen.content)?;
        Some(Self { added: Rc::clone(added), seen, nest: nest.clone() })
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
#[derive(Clone)]
pub(crate) struct LeftOut {
    pub added: Rc<Added>,
    /// The area it stands in, and what it is about there.
    pub area: String,
    pub about: About,
    pub seen_in: SeenIn,
}

/// Where the user sees something that was left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeenIn {
    /// It is a view of its own.
    Itself,
    /// In its area, with everybody who stands there.
    Area,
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
pub(crate) type Neighbour = (Rc<Added>, Result<Level, Refused>);

/// Everybody in an area, as they stand in this frame (module doc).
#[derive(Default)]
pub(crate) struct Composition {
    /// What it was made for.
    about: About,
    game: Option<String>,
    /// The outermost first.
    pub around: Vec<Level>,
    pub instead: Option<Level>,
    pub beside: Vec<Neighbour>,
    pub left_out: Vec<LeftOut>,
    /// What lies around what was there before all add-ons.
    pub nest: Nest,
    /// The heights that were asked for, each by its step and its width.
    heights: RefCell<Vec<(usize, u32, f32)>>,
}

impl Composition {
    /// The one of this frame at `at`, made for a room of `width` when nobody asked before.
    pub fn of(
        ui: &Ui,
        painter: &mut Painter<'_>,
        surface: &dyn Surface,
        (at, here): (&At<'_>, &Here),
        width: f32,
    ) -> Rc<Self> {
        let held = painter.places.composition(at.id);
        if let Some(own) = held.filter(|own| own.is_for(&at.spot)) {
            return own;
        }
        let own = Rc::new(Self::make(ui, painter, surface, (at, here), width));
        painter.places.compose(at.id, Rc::clone(&own));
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
        for added in here.around.iter().rev().filter(fits) {
            let Some(level) = Level::of(places, at, added, &nest) else { continue };
            let there = There::of(ui, painter, surface, (at, &level), width);
            if there.has_original && nest.takes(level.seen.size) {
                nest = nest.deeper(level.seen.size.levels);
                own.around.push(level);
            }
        }
        let around = nest.clone();
        // One the user picked for this game goes before one for all, also while it is not there.
        let picked = here.instead.iter().filter(fits);
        let picked = picked.min_by_key(|added| added.contribution.game.is_none());
        if let Some(level) = picked.and_then(|added| Level::of(places, at, added, &nest)) {
            let there = There::of(ui, painter, surface, (at, &level), width);
            if there.is_something() && nest.takes(level.seen.size) {
                nest = nest.deeper(level.seen.size.levels);
                if !there.has_original {
                    own.left_out = left_out(places, surface, (at, &level), &there.areas);
                }
                own.instead = Some(level);
            }
        }
        own.nest = nest;
        let beside = here.beside.iter().filter(fits).filter_map(|added| {
            let level = Level::of(places, at, added, &around)?;
            let has_room = around.takes(level.seen.size);
            Some((Rc::clone(added), if has_room { Ok(level) } else { Err(Refused::Large) }))
        });
        own.beside = beside.collect();
        own
    }

    /// The height of `step` at `width`, which `ask` says the first time.
    pub fn height(&self, step: usize, width: f32, ask: impl FnOnce() -> f32) -> f32 {
        let key = (step, width.to_bits());
        let held = self.heights.borrow().iter().find(|own| (own.0, own.1) == key).map(|own| own.2);
        held.unwrap_or_else(|| {
            let high = ask();
            self.heights.borrow_mut().push((key.0, key.1, high));
            high
        })
    }
}

/// What of a view is there now, once it is laid out.
#[derive(Default)]
struct There {
    has_original: bool,
    /// Whether it draws anything itself.
    has_own: bool,
    /// The areas it puts somewhere that lie in the one it stands in.
    areas: Vec<String>,
}

impl There {
    fn of(
        ui: &Ui,
        painter: &mut Painter<'_>,
        surface: &dyn Surface,
        (at, level): (&At<'_>, &Level),
        width: f32,
    ) -> Self {
        let places = painter.places;
        let (area, addon) = (at.spot.area, &level.added.addon);
        let look = (at.now.palette, at.id_of(level));
        ask_view(ui, &mut painter.borrowed(), (level, look), width, |d, node, id| {
            let mut own = Self::default();
            d.each_there(node, id, &mut |node| match &node.kind {
                Kind::Original => own.has_original = true,
                Kind::Region { name, .. } if is_inside(name, addon) => {
                    own.has_own |= places.here(name).is_some();
                }
                Kind::Region { name, .. } => {
                    if is_inside(name, area) && surface.knows(name) {
                        own.areas.push(name.clone());
                    }
                }
                _ => own.has_own |= is_seen(node),
            });
            own
        })
    }

    const fn is_something(&self) -> bool {
        self.has_original || self.has_own || !self.areas.is_empty()
    }
}

/// Whether a node is more than room for what stands in it.
fn is_seen(node: &Node) -> bool {
    let is_room = matches!(
        node.kind,
        Kind::Nothing
            | Kind::Newer
            | Kind::Row
            | Kind::Column
            | Kind::Wrap
            | Kind::Grid { .. }
            | Kind::Columns { .. }
            | Kind::Table
            | Kind::Stack
            | Kind::Split { .. }
            | Kind::Scroll
            | Kind::Spacer
    );
    !is_room || node.look.paint.is_some()
}

/// What the replacement `level` put nowhere and somebody else stands in; it puts these `areas`
/// somewhere.
fn left_out(
    places: &Places,
    surface: &dyn Surface,
    (at, level): (&At<'_>, &Level),
    areas: &[String],
) -> Vec<LeftOut> {
    let is_put = |name: &str| areas.iter().any(|own| own == name || is_inside(name, own));
    let is_other = |added: &Added| added.addon != level.added.addon;
    let mut left = Vec::new();
    // What stands in the area itself by an older way is gone with it too.
    for own in surface.held(at.spot.area).into_iter().filter(|own| is_other(&own.added)) {
        let Held { added, about, seen_in } = own;
        left.push(LeftOut { added, area: at.spot.area.to_owned(), about, seen_in });
    }
    for name in surface.areas(at.spot.area) {
        if is_put(&name) {
            continue;
        }
        for own in surface.held(&name).into_iter().filter(|own| is_other(&own.added)) {
            let Held { added, about, seen_in } = own;
            left.push(LeftOut { added, area: name.clone(), about, seen_in });
        }
        let Some(here) = places.here(&name) else { continue };
        let about = surface.about(&name).unwrap_or_else(|| at.spot.about.clone());
        let all = here.around.iter().chain(&here.instead).map(|own| (own, SeenIn::Area));
        for (added, seen_in) in all.chain(here.beside.iter().map(|own| (own, SeenIn::Itself))) {
            if !is_other(added) || !is_for(added, at.spot.game) {
                continue;
            }
            let spot = Spot { area: &name, about: &about, ..at.spot };
            let inner = At::lies_in(at, spot);
            if Level::of(places, &inner, added, &level.nest).is_some() {
                let (added, area, about) = (Rc::clone(added), name.clone(), about.clone());
                left.push(LeftOut { added, area, about, seen_in });
            }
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
