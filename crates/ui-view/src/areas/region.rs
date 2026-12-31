//! The regions in a view: one its add-on opens, with its own tree in it while nobody replaces that;
//! an area that lies in what the view stands around or instead of; and what was there before it
//! (`Kind::Original`).
//!
//! While nobody stands in a region of the add-on's own, its tree is drawn as every other part of the
//! view is. Else it is the surface of an area ([`Tree`]): a view of its own, which a node of another
//! add-on's tree calls for. Another region in that tree which somebody puts elsewhere is drawn as it
//! is: who stands in it was asked where it was put. What the view itself stands around, and the areas
//! in that, stand in it once, in whichever of its regions they are
//! ([`Level::puts`](super::composed::Level::puts)).
//!
//! In what an add-on makes of those who stand in a place ([`super::arranged`]) every `Kind::Guest` is
//! one of them, in the add-on's own colours and with its own hands; a part of the arranging view
//! itself is the child of its node.

use std::borrow::Cow;
use std::iter::once;
use std::ops::Deref;

use backspin_contract::Blob;
use backspin_contract::area::{Side, is_inside};
use backspin_contract::link::About;
use backspin_contract::view::{Kind, Node};
use bsp_i18n::t;
use bsp_view::{Id, Size, look};
use egui::{Rect, ScrollArea, Sense, Ui, vec2};
use ui_theme::theme::Palette;

use super::arranged::{Arranger, Guests, Shown};
use super::nest::Nest;
use super::{At, Level, Now, Spot, Stand, Subject, Surface, Walk, ask_view, besides, draw_view};
use crate::limits::{self, Refused};
use crate::painter::{Drawer, Hand, Painter, done, lent};
use crate::places::{Added, Here};
use crate::stage::{area as own_rect, eid, scrolling};

/// Whose place a node in an arrangement is.
#[derive(Clone, Copy)]
enum Leaf<'n> {
    /// A part of the view itself, the child of the node.
    Its,
    View(&'n Level, &'n At<'n>),
    /// A line that says why nothing is there.
    Line(&'n Shown),
}

/// What a node stands for.
enum Is<'n> {
    /// A region of the add-on whose view it is, and what that is about.
    Ours(&'n str, &'n Blob),
    /// An area that lies in the one the view stands around or instead of.
    Inside(&'n str),
    Original,
    /// Where the view that stands instead of an area has the others.
    Others,
    /// One of those this tree arranges.
    One(Leaf<'n>),
    /// Nothing the view could hold here.
    Nothing,
}

fn which<'n, 'a: 'n>(d: &Drawer<'_, 'a>, node: &'n Node) -> Is<'n> {
    let stand = d.stage.painter.stand.as_ref();
    match &node.kind {
        Kind::Guest(name) => {
            let Some(guests) = d.stage.painter.guests else { return Is::Nothing };
            Is::One(match guests.shown(d.stage.painter.places, name) {
                Some(Shown::View(level)) => Leaf::View(level, guests.at()),
                Some(shown) => Leaf::Line(shown),
                None => Leaf::Its,
            })
        }
        Kind::Added => match stand.and_then(|own| own.own.arranged.as_ref()) {
            Some(arranged) if arranged.stands_at(node) => Is::Others,
            _ => Is::Nothing,
        },
        Kind::Original if stand.is_some() => Is::Original,
        Kind::Region { name, subject } if is_inside(name, &d.stage.added.addon) => {
            Is::Ours(name, subject)
        }
        // In the original it is there already.
        Kind::Region { name, .. }
            if stand.is_some_and(|own| {
                let has_it = own.of.is_some_and(|level| level.has_original);
                !has_it && is_inside(name, own.at.spot.area) && own.surface.knows(name)
            }) =>
        {
            Is::Inside(name)
        }
        _ => Is::Nothing,
    }
}

pub(crate) fn wide<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id) -> f32 {
    match which(d, node) {
        Is::Ours(..) if node.children.is_empty() => look::APP_PART,
        Is::Ours(..) => {
            let all = bsp_view::children(node, id);
            all.map(|(own, id)| d.wide(ui, own, id)).fold(0.0, f32::max)
        }
        // As much as there is; in a row it gives way to what stands beside it.
        Is::Inside(_) | Is::Original | Is::One(Leaf::Line(_)) => d.stage.place.x,
        Is::Others => {
            let width = d.stage.place.x;
            others(d, (node, id), |d, (node, id)| {
                d.begin(ui, node, id, width);
                d.wide(ui, node, id)
            })
        }
        Is::One(Leaf::Its) => {
            let all = bsp_view::children(node, id);
            all.map(|(own, id)| d.wide(ui, own, id)).fold(0.0, f32::max)
        }
        Is::One(Leaf::View(level, at)) => {
            let width = d.stage.place.x;
            one(d, ui, (level, at), width, |d, node, id| d.wide(ui, node, id))
        }
        Is::Nothing => 0.0,
    }
}

pub(crate) fn high<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    (node, id): (&'d Node, Id),
    width: f32,
) -> f32 {
    d.stage.is_asked_at(node, width);
    match which(d, node) {
        Is::Ours(name, about) => match d.stage.painter.places.here(name) {
            None => d.stacked(ui, node, id, width),
            Some(here) => {
                let own = (name, about, &*here);
                ours(d, ui, (node, id, width), own, |ui, mut stand, painter| {
                    stand.high(ui, painter, width)
                })
            }
        },
        Is::Inside(name) => {
            inside(d, ui, (name, width), |ui, mut stand, painter| stand.high(ui, painter, width))
        }
        Is::Original => original(d, |mut stand, painter| stand.high(ui, painter, width)),
        Is::Others => others(d, (node, id), |d, (node, id)| {
            d.begin(ui, node, id, width);
            d.high(ui, node, id, width)
        }),
        Is::One(Leaf::Its) => d.stacked(ui, node, id, width),
        Is::One(Leaf::View(level, at)) => {
            one(d, ui, (level, at), width, |d, node, id| d.high(ui, node, id, width))
        }
        Is::One(Leaf::Line(_)) => besides::LINE,
        Is::Nothing => 0.0,
    }
}

pub(crate) fn fills<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node) -> bool {
    let width = d.stage.place.x;
    match which(d, node) {
        Is::Ours(name, about) => match d.stage.painter.places.here(name) {
            None => node.children.iter().any(|child| d.gives_way(ui, child)),
            Some(here) => {
                let (id, own) = (d.stage.id_in_view(node), (name, about, &*here));
                ours(d, ui, (node, id, width), own, |ui, mut own, painter| own.fills(ui, painter))
            }
        },
        Is::Inside(name) => {
            inside(d, ui, (name, width), |ui, mut stand, painter| stand.fills(ui, painter))
        }
        Is::Original => original(d, |mut stand, painter| stand.fills(ui, painter)),
        Is::Others => {
            let id = d.stage.id_in_view(node);
            others(d, (node, id), |d, (node, id)| {
                d.begin(ui, node, id, width);
                d.gives_way(ui, node)
            })
        }
        Is::One(_) if d.stage.painter.guests.is_some_and(Guests::fill) => true,
        Is::One(Leaf::Its) => node.children.iter().any(|child| d.gives_way(ui, child)),
        Is::One(Leaf::View(level, at)) => {
            one(d, ui, (level, at), width, |d, node, _| d.gives_way(ui, node))
        }
        Is::One(Leaf::Line(_)) | Is::Nothing => false,
    }
}

pub(crate) fn draw<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &mut Ui,
    (node, id): (&'d Node, Id),
    rect: Rect,
) {
    match which(d, node) {
        Is::Ours(name, about) => match d.stage.painter.places.here(name) {
            None => d.column(ui, node, id, own_rect(rect)),
            Some(here) => {
                let own = (name, about, &*here);
                ours(d, ui, (node, id, rect.width()), own, |ui, mut stand, painter| {
                    stand.draw(ui, painter, rect);
                });
            }
        },
        Is::Inside(name) => {
            if puts(d, name) {
                inside(d, ui, (name, rect.width()), |ui, mut stand, painter| {
                    stand.draw(ui, painter, rect);
                });
            }
        }
        Is::Original => {
            if puts(d, "") {
                original(d, |mut stand, painter| stand.draw(ui, painter, rect));
            }
        }
        Is::Others => others(d, (node, id), |d, (node, id)| {
            d.begin(ui, node, id, rect.width());
            d.hear(ui);
            d.stage.stands_in(rect);
            d.draw(ui, node, id, own_rect(rect));
            done(d, ui);
        }),
        Is::One(Leaf::Its) => its(d, ui, (node, id), rect),
        Is::One(Leaf::View(level, at)) => {
            let (mut painter, _) = lend(d);
            draw_view(ui, &mut painter, (level, at), rect);
        }
        Is::One(Leaf::Line(shown)) => match shown {
            Shown::Refused(added) => {
                besides::line(ui, rect, &limits::words(&Refused::Large, &added.addon_name));
            }
            _ => besides::line(ui, rect, t!("areas.nothing")),
        },
        Is::Nothing => {}
    }
}

/// Draws a part of the arranging view itself: where it is higher than its room and does not scroll
/// in that, all of it does.
fn its<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, (node, id): (&'d Node, Id), rect: Rect) {
    let high = d.stacked(ui, node, id, rect.width());
    let scrolls = node.children.iter().any(|child| d.gives_way(ui, child));
    if scrolls || high <= rect.height() + 0.5 {
        return d.column(ui, node, id, own_rect(rect));
    }
    ui_widgets::within(ui, rect, |ui| {
        let area = ScrollArea::vertical().id_salt(eid(id)).auto_shrink(false);
        let own = scrolling::known(ui, eid(id));
        scrolling::show_carried(area, ui, (own, false), |ui| {
            let (room, _) = ui.allocate_exact_size(vec2(rect.width(), high), Sense::hover());
            d.column(ui, node, id, own_rect(room));
        });
    });
}

/// Whether the area `name`, or what the view stands around where it has no name, is drawn in the view
/// now for the first time.
fn puts(d: &Drawer<'_, '_>, name: &str) -> bool {
    let level = d.stage.painter.stand.as_ref().and_then(|own| own.of);
    level.is_some_and(|level| level.puts(name))
}

/// Goes with `walk` through what stands for `node` now; whether that is what the view itself has
/// there.
pub(super) fn walk<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    (node, id): (&'d Node, Id),
    walk: &mut Walk<'_>,
) -> bool {
    if !matches!(node.kind, Kind::Original | Kind::Region { .. } | Kind::Added | Kind::Guest(_)) {
        return true;
    }
    let width = d.stage.asked_at(node).unwrap_or_else(|| d.room_wide());
    match which(d, node) {
        Is::Ours(name, about) => {
            let Some(here) = d.stage.painter.places.here(name) else { return true };
            let own = (name, about, &*here);
            ours(d, ui, (node, id, width), own, |ui, mut stand, painter| {
                stand.walk(ui, painter, width, walk);
            });
        }
        Is::Inside(name) => inside(d, ui, (name, width), |ui, mut stand, painter| {
            stand.walk(ui, painter, width, walk);
        }),
        Is::Original => original(d, |mut stand, painter| stand.walk(ui, painter, width, walk)),
        Is::Others => others(d, (node, id), |d, (node, id)| {
            d.begin(ui, node, id, width);
            walk.tree(ui, d, once((node, id)), width);
        }),
        Is::One(leaf) => {
            passes(d, node);
            match leaf {
                Leaf::Its => walk.tree(ui, d, bsp_view::children(node, id), width),
                Leaf::View(level, at) if walk.by.asks_guests() => {
                    one(d, ui, (level, at), width, |d, node, id| {
                        walk.view(ui, d, (node, id), width);
                    });
                }
                Leaf::View(..) | Leaf::Line(_) => walk.by.reads(),
            }
        }
        Is::Nothing if d.stage.painter.stand.is_none() => walk.by.stops_at(node, width),
        Is::Nothing => {}
    }
    false
}

/// The user finds those of an arrangement that are in `node`.
pub(super) fn passes(d: &Drawer<'_, '_>, node: &Node) {
    if let Some(guests) = d.stage.painter.guests {
        guests.finds(node);
    }
}

/// The painter of a view for something in it, and what the view stands around.
fn lend<'x>(d: &'x mut Drawer<'_, '_>) -> (Painter<'x>, Option<Stand<'x>>) {
    let is_resting = d.stage.is_resting();
    let Painter { places, pictures, parts, players, stand, nest, paints, .. } =
        &mut *d.stage.painter;
    let painter = Painter {
        places,
        pictures: &mut **pictures,
        parts: &mut **parts,
        players: lent(players),
        stand: None,
        nest: nest.clone(),
        paints: if is_resting { paints.at_most_painted() } else { *paints },
        guests: None,
    };
    (painter, stand.as_mut().map(Stand::again))
}

/// Does `then` in a region of the view itself, whose tree is what is there.
fn ours<'d, U: Deref<Target = Ui>, R>(
    d: &mut Drawer<'d, '_>,
    ui: U,
    (node, id, width): (&'d Node, Id, f32),
    (name, subject, here): (&str, &Blob, &Here),
    then: impl FnOnce(U, Stand<'_>, &mut Painter<'_>) -> R,
) -> R {
    let (added, about, palette, place) =
        (d.stage.added, d.stage.about, d.stage.palette, d.stage.place);
    let (nest, lives) = (d.stage.nest(), &d.stage.root().look.lives);
    let fills = node.children.iter().any(|child| d.gives_way(&ui, child));
    let mut node = Cow::Borrowed(node);
    if !lives.is_empty() {
        // The conditions in it ask for what the whole view remembers.
        node.to_mut().look.lives.clone_from(lives);
    }
    let own = About::Own(subject.clone());
    let spot = Spot { area: name, about: &own, game: None };
    let gap = bsp_view::gap(&node);
    let at = At::new(Now::of(&ui), spot, (id, nest.clone()), (Side::Below, gap));
    let at = At { fills, ..at };
    let nest = nest.enter(name).unwrap_or(nest);
    let is_resting = d.stage.is_resting();
    let (mut painter, outer) = lend(d);
    let mut tree = Tree { name, added, about, node, id, palette, nest, place, outer, is_resting };
    at.stands(ui, &mut painter, &mut tree, (here, width), then)
}

/// Does `then` with the hand on what the view makes of the others at its `Kind::Added`.
fn others<'d, R: Default>(
    d: &mut Drawer<'d, '_>,
    (node, id): (&'d Node, Id),
    then: impl for<'x, 'p> FnOnce(&mut Drawer<'x, 'p>, (&'x Node, Id)) -> R,
) -> R {
    let hand = &d.stage;
    let by = Arranger {
        added: hand.added,
        about: hand.about,
        root: hand.root(),
        node,
        id,
        palette: hand.palette,
        nest: hand.nest(),
        place: hand.place,
        is_resting: hand.is_resting(),
    };
    let (mut painter, Some(stand)) = lend(d) else { return R::default() };
    let (composed, at) = (stand.own, stand.at);
    let Some(arranged) = &composed.arranged else { return R::default() };
    arranged.ask(&mut painter, &by, (at, Some(stand)), then)
}

/// Asks the view of one of those this tree arranges.
fn one<R: Default>(
    d: &mut Drawer<'_, '_>,
    ui: &Ui,
    (level, at): (&Level, &At<'_>),
    width: f32,
    ask: impl for<'x, 'p> FnOnce(&mut Drawer<'x, 'p>, &'x Node, Id) -> R,
) -> R {
    let look = (at.now.palette, at.id_of(level));
    ask_view(ui, &mut lend(d).0, (level, look), width, ask)
}

/// Does `then` in the area `name`, which lies in the one the view stands around or instead of.
fn inside<U: Deref<Target = Ui>, R: Default>(
    d: &mut Drawer<'_, '_>,
    ui: U,
    (name, width): (&str, f32),
    then: impl FnOnce(U, Stand<'_>, &mut Painter<'_>) -> R,
) -> R {
    let nest = d.stage.nest();
    let here = d.stage.painter.places.here(name).unwrap_or_default();
    let (mut painter, Some(stand)) = lend(d) else { return R::default() };
    let own = stand.surface.about(name);
    let outer = stand.at.spot.at(name);
    let spot =
        own.as_ref().map_or(outer, |(about, game)| Spot { about, game: game.as_deref(), ..outer });
    let at = At { nest, ..At::lies_in(stand.at, spot) };
    at.stands(ui, &mut painter, &mut *stand.surface, (&here, width), then)
}

/// Does `then` with what was there before the view.
fn original<R: Default>(
    d: &mut Drawer<'_, '_>,
    then: impl FnOnce(Stand<'_>, &mut Painter<'_>) -> R,
) -> R {
    let (mut painter, Some(stand)) = lend(d) else { return R::default() };
    then(stand, &mut painter)
}

/// The tree an add-on has in a region it opens, as what others stand around or instead of.
struct Tree<'x> {
    /// The region.
    name: &'x str,
    added: &'x Added,
    about: &'x About,
    node: Cow<'x, Node>,
    id: Id,
    palette: Palette,
    /// What lies around what is in it.
    nest: Nest,
    place: Size,
    /// What the view with the region stands around itself.
    outer: Option<Stand<'x>>,
    /// The view with the region is only painted.
    is_resting: bool,
}

impl Tree<'_> {
    /// Does `then` with the hand on `area`: the region, or one that lies in it.
    fn ask<R: Default>(
        &mut self,
        painter: &mut Painter<'_>,
        area: &str,
        then: impl for<'d, 'p> FnOnce(&mut Drawer<'d, 'p>, (&'d Node, Id)) -> R,
    ) -> R {
        let Self { name, added, about, node, id, palette, nest, place, outer, is_resting } = self;
        let found = if area == *name { Some((&**node, *id)) } else { find(node, *id, area) };
        let Some((node, id)) = found else { return R::default() };
        let mut painter = painter.standing(outer.as_mut().map(Stand::again));
        let mut d = Hand::view(&mut painter, (added, about, node), (*palette, id), nest.clone());
        d.stage.place = *place;
        d.stage.rests(*is_resting);
        then(&mut d, (node, id))
    }
}

/// Each of them is asked for its own default alone: who stands in one that lies in the region was
/// asked where the view that replaced the region put it.
impl Surface for Tree<'_> {
    fn high(&mut self, ui: &Ui, painter: &mut Painter<'_>, area: &str, width: f32) -> f32 {
        self.ask(painter, area, |d, (node, id)| {
            d.begin(ui, node, id, width);
            d.stacked(ui, node, id, width)
        })
    }

    fn draw(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, area: &str, rect: Rect) {
        self.ask(painter, area, |d, (node, id)| {
            d.begin(ui, node, id, rect.width());
            d.hear(ui);
            d.stage.stands_in(rect);
            d.column(ui, node, id, own_rect(rect));
            done(d, ui);
        });
    }

    fn walk(
        &mut self,
        ui: &Ui,
        painter: &mut Painter<'_>,
        (area, width): (&str, f32),
        walk: &mut Walk<'_>,
    ) {
        self.ask(painter, area, |d, (node, id)| {
            d.begin(ui, node, id, width);
            walk.tree(ui, d, bsp_view::children(node, id), width);
        });
    }

    fn fills(&mut self, ui: &Ui, painter: &mut Painter<'_>, area: &str) -> bool {
        self.ask(painter, area, |d, (node, _)| {
            node.children.iter().any(|child| d.gives_way(ui, child))
        })
    }

    fn knows(&self, area: &str) -> bool {
        area == self.name || find(&self.node, self.id, area).is_some()
    }

    fn areas(&self, area: &str) -> Vec<String> {
        let all = self.node.regions();
        let all = all.into_iter().map(|(name, _)| name).filter(|name| is_inside(name, area));
        all.map(str::to_owned).collect()
    }

    fn arranger(&self, area: &str) -> Option<Arranger<'_>> {
        let own = (area == self.name).then_some((&*self.node, self.id));
        let (node, id) = own.or_else(|| find(&self.node, self.id, area))?;
        let is_said = node.children.iter().any(|own| matches!(own.kind, Kind::Arranged(_)));
        is_said.then(|| Arranger {
            added: self.added,
            about: self.about,
            root: &self.node,
            node,
            id: id.with("others"),
            palette: self.palette,
            nest: self.nest.clone(),
            place: self.place,
            is_resting: self.is_resting,
        })
    }

    fn about(&self, area: &str) -> Option<Subject> {
        match &find(&self.node, self.id, area)?.0.kind {
            Kind::Region { subject, .. } => Some((About::Own(subject.clone()), None)),
            _ => None,
        }
    }
}

/// The region `name` in a tree, with the id it has there.
fn find<'n>(node: &'n Node, id: Id, name: &str) -> Option<(&'n Node, Id)> {
    let is_it = |node: &Node| matches!(&node.kind, Kind::Region { name: own, .. } if own == name);
    bsp_view::children(node, id).find_map(|(child, id)| {
        if is_it(child) { Some((child, id)) } else { find(child, id, name) }
    })
}

/// The id `own`, a node of the tree, has there.
pub(crate) fn id_in(tree: (&Node, Id), own: &Node) -> Option<Id> {
    if std::ptr::eq(tree.0, own) {
        return Some(tree.1);
    }
    bsp_view::children(tree.0, tree.1).find_map(|child| id_in(child, own))
}
