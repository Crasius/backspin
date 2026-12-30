//! The regions in a view: one its add-on opens, with its own tree in it while nobody replaces that;
//! an area that lies in what the view stands around or instead of; and what was there before it
//! (`Kind::Original`).
//!
//! While others only stand beside what is in a region, its tree is drawn as every other part of the
//! view is. Around or instead of it, the tree is the surface of an area ([`Tree`]): a view of its
//! own, which a node of another add-on's tree calls for.

use std::borrow::Cow;

use backspin_contract::Blob;
use backspin_contract::area::{self, Side, is_inside};
use backspin_contract::link::About;
use backspin_contract::view::{Kind, Node};
use bsp_view::{Id, Size, look};
use egui::{Rect, Ui};
use ui_theme::theme::Palette;

use super::nest::Nest;
use super::{At, Now, Spot, Stand, Surface, besides};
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
            if stand.is_some_and(|own| is_inside(name, own.at.spot.area))
                && !d.stage.root().holds_original() =>
        {
            Is::Inside(name)
        }
        _ => Is::Nothing,
    }
}

/// Who stands in a region of the view itself.
fn others(d: &Drawer<'_, '_>, name: &str) -> Others {
    match d.stage.painter.places.here(name) {
        None => Others::None,
        Some(here) if here.around.is_empty() && here.instead.is_empty() => Others::Beside(here),
        Some(here) => Others::Around(here),
    }
}

enum Others {
    None,
    Beside(std::rc::Rc<Here>),
    Around(std::rc::Rc<Here>),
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
    let now = Now::of(ui);
    match which(d, node) {
        Is::Ours(name, about) => match others(d, name) {
            Others::None => d.stacked(ui, node, id, width),
            Others::Beside(here) => {
                let own = d.stacked(ui, node, id, width);
                ours(d, now, (node, id), (name, about, &here), |stand, painter| {
                    besides::sizes(ui, painter, (stand.at, stand.levels), width).high(own)
                })
            }
            Others::Around(here) => {
                ours(d, now, (node, id), (name, about, &here), |mut stand, painter| {
                    stand.high(ui, painter, width)
                })
            }
        },
        Is::Inside(name) => {
            inside(d, now, name, |mut stand, painter| stand.high(ui, painter, width))
        }
        Is::Original => original(d, |mut stand, painter| stand.high(ui, painter, width)),
        Is::Nothing => 0.0,
    }
}

pub(crate) fn fills<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node) -> bool {
    let now = Now::of(ui);
    match which(d, node) {
        Is::Ours(name, about) => match others(d, name) {
            Others::None | Others::Beside(_) => {
                node.children.iter().any(|child| d.gives_way(ui, child))
            }
            Others::Around(here) => {
                // Nothing of the state of a view is asked for here.
                let id = Id::of(name);
                ours(d, now, (node, id), (name, about, &here), |mut stand, painter| {
                    stand.fills(ui, painter)
                })
            }
        },
        Is::Inside(name) => inside(d, now, name, |mut stand, painter| stand.fills(ui, painter)),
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
    let now = Now::of(ui);
    match which(d, node) {
        Is::Ours(name, about) => match others(d, name) {
            Others::None => d.column(ui, node, id, own_rect(rect)),
            Others::Beside(here) => {
                let high = d.stacked(ui, node, id, rect.width());
                let own = rect.with_max_y(rect.top() + high);
                d.column(ui, node, id, own_rect(own));
                ours(d, now, (node, id), (name, about, &here), |stand, painter| {
                    let own = (stand.at, stand.levels);
                    let (_, places) = besides::split(ui, painter, own, rect);
                    besides::draw(ui, painter, own, &places);
                });
            }
            Others::Around(here) => {
                ours(d, now, (node, id), (name, about, &here), |mut stand, painter| {
                    stand.draw(ui, painter, rect);
                });
            }
        },
        Is::Inside(name) => {
            if d.stage.puts(name) {
                inside(d, now, name, |mut stand, painter| stand.draw(ui, painter, rect));
            }
        }
        Is::Original => {
            if d.stage.puts("") {
                original(d, |mut stand, painter| stand.draw(ui, painter, rect));
            }
        }
        Is::Nothing => {}
    }
}

/// The painter of a view for something in it, and what the view stands around.
fn lend<'x>(d: &'x mut Drawer<'_, '_>) -> (Painter<'x>, Option<Stand<'x>>) {
    let Painter { places, pictures, parts, stand, levels } = &mut *d.stage.painter;
    let (pictures, parts, levels) = (&mut **pictures, &mut **parts, *levels);
    let painter = Painter { places, pictures, parts, stand: None, levels };
    (painter, stand.as_mut().map(Stand::again))
}

/// Does `then` in a region of the view itself, whose tree is what is there.
fn ours<'d, R>(
    d: &mut Drawer<'d, '_>,
    now: Now,
    (node, id): (&'d Node, Id),
    (name, subject, here): (&str, &Blob, &Here),
    then: impl FnOnce(Stand<'_>, &mut Painter<'_>) -> R,
) -> R {
    let (added, about, palette, place) =
        (d.stage.added, d.stage.about, d.stage.palette, d.stage.place);
    let (nest, lives) = (d.stage.nest(), &d.stage.root().look.lives);
    let mut node = Cow::Borrowed(node);
    if !lives.is_empty() {
        // The conditions in it ask for what the whole view remembers.
        node.to_mut().look.lives.clone_from(lives);
    }
    let own = About::Own(subject.clone());
    let spot = Spot { area: name, about: &own, game: None };
    let gap = bsp_view::gap(&node);
    let at = At::new(now, spot, (id, nest.clone()), (Side::Below, gap));
    let nest = nest.enter(name).unwrap_or(nest);
    let (mut painter, outer) = lend(d);
    let mut tree = Tree { name, added, about, node, id, palette, nest, place, outer };
    at.stands(&mut painter, &mut tree, here, then)
}

/// Does `then` in the area `name`, which lies in the one the view stands around or instead of.
fn inside<R: Default>(
    d: &mut Drawer<'_, '_>,
    now: Now,
    name: &str,
    then: impl FnOnce(Stand<'_>, &mut Painter<'_>) -> R,
) -> R {
    let nest = d.stage.nest();
    let here = d.stage.painter.places.here(name).unwrap_or_default();
    let (mut painter, Some(stand)) = lend(d) else { return R::default() };
    let about = stand.surface.about(name);
    let outer = stand.at.spot;
    let spot = Spot { area: name, about: about.as_ref().unwrap_or(outer.about), ..outer };
    let at = At::inside(now, spot, nest);
    // The same region may stand on the page once for each match.
    let id = if area::is_the_apps(name) { at.id } else { stand.at.id.with(name) };
    At { id, ..at }.stands(&mut painter, &mut *stand.surface, &here, then)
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
}

impl Tree<'_> {
    /// Does `then` with the hand on `area`: the region, or one that lies in it.
    fn ask<R: Default>(
        &mut self,
        painter: &mut Painter<'_>,
        area: &str,
        then: impl for<'d, 'p> FnOnce(&mut Drawer<'d, 'p>, (&'d Node, Id)) -> R,
    ) -> R {
        let Self { name, added, about, node, id, palette, nest, place, outer } = self;
        let found = if area == *name { Some((&**node, *id)) } else { find(node, *id, area) };
        let Some((node, id)) = found else { return R::default() };
        let mut painter = painter.standing(outer.as_mut().map(Stand::again));
        let mut d = Hand::view(&mut painter, (added, about, node), (*palette, id), nest.clone());
        d.stage.place = *place;
        then(&mut d, (node, id))
    }
}

impl Surface for Tree<'_> {
    fn high(&mut self, ui: &Ui, painter: &mut Painter<'_>, area: &str, width: f32) -> f32 {
        let is_whole = area == self.name;
        self.ask(painter, area, |d, (node, id)| {
            d.begin(ui, node, id, width);
            if is_whole { d.stacked(ui, node, id, width) } else { high(d, ui, (node, id), width) }
        })
    }

    fn draw(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, area: &str, rect: Rect) {
        let is_whole = area == self.name;
        self.ask(painter, area, |d, (node, id)| {
            d.begin(ui, node, id, rect.width());
            d.hear(ui);
            d.stage.stands_in(rect);
            if is_whole {
                d.column(ui, node, id, own_rect(rect));
            } else {
                draw(d, ui, (node, id), rect);
            }
            done(d, ui);
        });
    }

    fn fills(&mut self, ui: &Ui, painter: &mut Painter<'_>, area: &str) -> bool {
        self.ask(painter, area, |d, (node, _)| {
            node.children.iter().any(|child| d.gives_way(ui, child))
        })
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
