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

use std::borrow::Cow;
use std::ops::Deref;

use backspin_contract::Blob;
use backspin_contract::area::{Side, is_inside};
use backspin_contract::link::About;
use backspin_contract::view::{Kind, Node};
use bsp_view::{Id, Size, look};
use egui::{Rect, Ui};
use ui_theme::theme::Palette;

use super::nest::Nest;
use super::{At, Now, Spot, Stand, Surface, Walk};
use crate::painter::{Drawer, Hand, Painter, done};
use crate::places::{Added, Here};
use crate::stage::area as own_rect;

/// What a node stands for.
enum Is<'n> {
    /// A region of the add-on whose view it is, and what that is about.
    Ours(&'n str, &'n Blob),
    /// An area that lies in the one the view stands around or instead of.
    Inside(&'n str),
    Original,
    /// Nothing the view could hold here.
    Nothing,
}

fn which<'n>(d: &Drawer<'_, '_>, node: &'n Node) -> Is<'n> {
    let stand = d.stage.painter.stand.as_ref();
    match &node.kind {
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
        Is::Inside(_) | Is::Original => d.stage.place.x,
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
        Is::Nothing => false,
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
        Is::Nothing => {}
    }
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
    if !matches!(node.kind, Kind::Original | Kind::Region { .. }) {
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
        Is::Nothing if d.stage.painter.stand.is_none() => walk.by.stops_at(node),
        Is::Nothing => {}
    }
    false
}

/// The painter of a view for something in it, and what the view stands around.
fn lend<'x>(d: &'x mut Drawer<'_, '_>) -> (Painter<'x>, Option<Stand<'x>>) {
    let is_resting = d.stage.is_resting();
    let Painter { places, pictures, parts, stand, nest, paints } = &mut *d.stage.painter;
    let painter = Painter {
        places,
        pictures: &mut **pictures,
        parts: &mut **parts,
        stand: None,
        nest: nest.clone(),
        paints: if is_resting { paints.at_most_painted() } else { *paints },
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
    let about = stand.surface.about(name);
    let outer = stand.at.spot;
    let spot = Spot { area: name, about: about.as_ref().unwrap_or(outer.about), ..outer };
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

    fn about(&self, area: &str) -> Option<About> {
        match &find(&self.node, self.id, area)?.0.kind {
            Kind::Region { subject, .. } => Some(About::Own(subject.clone())),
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
