//! A walk through everything that really stands somewhere in this frame, from the outside in: the
//! views, the nodes that take room in them, and what the app draws between them.
//!
//! It is how a frame begins. The same walk finds out whether a view holds what it stands around,
//! before that view counts at all ([`There`]), and then takes the keys of what is there ([`Keys`]):
//! before the app takes its own, and before anything is drawn. It goes by the composition the
//! drawing goes by, so a part that was replaced, one that is folded away and what stands in it are
//! nowhere on its way.

use std::iter::once;

use backspin_contract::area::is_inside;
use backspin_contract::view::{Kind, Node};
use bsp_view::Id;
use egui::Ui;

use super::composed::Level;
use super::{At, Spot, Surface, ask_view, region};
use crate::controls::menus;
use crate::nodes::items;
use crate::painter::{Drawer, Painter, Paints};

/// Who goes along.
pub(crate) trait Goes {
    /// A view that is laid out for `width`; whether to go into it.
    fn comes_to<'d>(
        &mut self,
        _: &Ui,
        _: &mut Drawer<'d, '_>,
        _view: (&'d Node, Id),
        _width: f32,
    ) -> bool {
        true
    }

    /// A node of the view it is in.
    fn sees<'d>(&mut self, ui: &Ui, d: &mut Drawer<'d, '_>, node: &'d Node);

    /// The line that stands for a view that is not shown.
    fn reads(&mut self) {}

    /// A node for what the view stands around, while nobody knows yet what that is.
    fn stops_at(&mut self, _: &Node) {}
}

/// A walk that goes on through what the app draws itself ([`Surface::walk`]).
pub struct Walk<'w> {
    pub(crate) by: &'w mut dyn Goes,
}

impl Walk<'_> {
    /// Goes through the area at `spot` with everybody who stands in it; it is `width` wide.
    pub fn area(
        &mut self,
        ui: &Ui,
        painter: &mut Painter<'_>,
        surface: &mut dyn Surface,
        spot: Spot<'_>,
        width: f32,
    ) {
        match painter.places.here(spot.area) {
            None => surface.walk(ui, painter, (spot.area, width), self),
            Some(here) => {
                let at = At::of_the_app(ui, painter, spot);
                at.stands(ui, painter, surface, (&here, width), |ui, mut own, painter| {
                    own.walk(ui, painter, width, self);
                });
            }
        }
    }

    /// Goes to a view of an add-on, which is asked at `width`.
    pub(crate) fn view<'d>(
        &mut self,
        ui: &Ui,
        d: &mut Drawer<'d, '_>,
        (node, id): (&'d Node, Id),
        width: f32,
    ) {
        if self.by.comes_to(ui, d, (node, id), width) {
            self.tree(ui, d, once((node, id)), width);
        }
    }

    /// Goes through `nodes` of a view, which stand below each other in `width`.
    pub(super) fn tree<'d>(
        &mut self,
        ui: &Ui,
        d: &mut Drawer<'d, '_>,
        nodes: impl Iterator<Item = (&'d Node, Id)>,
        width: f32,
    ) {
        for (node, id) in nodes {
            // How wide a region in it is, only the layout says.
            if has_guests(d, node) {
                d.high(ui, node, id, width);
            }
            d.each_there(node, id, &mut |d, node, id| {
                let is_its_own = region::walk(d, ui, (node, id), self);
                if is_its_own {
                    self.by.sees(ui, d, node);
                }
                // Somebody who is folded away is not even asked.
                is_its_own && !(holds_one(node) && items::is_folded(d, ui, node, id))
            });
        }
    }
}

/// Whether somebody stands in a place in `node`.
fn has_guests(d: &Drawer<'_, '_>, node: &Node) -> bool {
    let has_own = match &node.kind {
        Kind::Region { name, .. } => d.stage.painter.places.here(name).is_some(),
        Kind::Added | Kind::Guest(_) => true,
        _ => false,
    };
    has_own || node.children.iter().any(|child| has_guests(d, child))
}

/// Whether `node` has a part of an arrangement in it.
fn holds_one(node: &Node) -> bool {
    node.children.iter().any(|own| matches!(own.kind, Kind::Guest(_)))
}

/// What of a view is there now.
pub(super) struct There<'s> {
    surface: &'s dyn Surface,
    /// The area it stands in.
    area: &'s str,
    /// Whether what it stands around is in it.
    pub has_original: bool,
    /// Whether it draws anything itself.
    has_own: bool,
    /// The areas it puts somewhere that lie in the one it stands in.
    pub areas: Vec<String>,
    /// Whether it has a place for the others in it.
    pub has_added: bool,
}

impl<'s> There<'s> {
    /// Of `level`, in an area that is `width` wide.
    pub fn of(
        ui: &Ui,
        painter: &mut Painter<'_>,
        surface: &'s dyn Surface,
        (at, level): (&At<'s>, &Level),
        width: f32,
    ) -> Self {
        let area = at.spot.area;
        let mut own = Self {
            surface,
            area,
            has_original: false,
            has_own: false,
            areas: Vec::new(),
            has_added: false,
        };
        let mut walk = Walk { by: &mut own };
        let mut painter = Painter { paints: Paints::Nothing, ..painter.borrowed() };
        let look = (at.now.palette, at.id_of(level));
        ask_view(ui, &mut painter, (level, look), width, |d, node, id| {
            walk.tree(ui, d, once((node, id)), width);
        });
        own
    }

    pub const fn is_something(&self) -> bool {
        self.has_original || self.has_own || !self.areas.is_empty()
    }
}

impl Goes for There<'_> {
    fn sees<'d>(&mut self, _: &Ui, _: &mut Drawer<'d, '_>, node: &'d Node) {
        self.has_own |= is_seen(node);
    }

    fn reads(&mut self) {
        self.has_own = true;
    }

    fn stops_at(&mut self, node: &Node) {
        match &node.kind {
            Kind::Original => self.has_original = true,
            Kind::Region { name, .. } if is_inside(name, self.area) && self.surface.knows(name) => {
                self.areas.push(name.clone());
            }
            Kind::Added => {
                self.has_added = true;
                // Where it puts the others, it can put these too.
                let is_said = |own: &&Node| matches!(own.kind, Kind::Arranged(_));
                for own in node.children.iter().filter(is_said) {
                    self.has_original |= own.holds_original();
                    let here = own.regions().into_iter().map(|(name, _)| name);
                    let here = here
                        .filter(|name| is_inside(name, self.area) && self.surface.knows(name))
                        .map(str::to_owned);
                    self.areas.extend(here);
                }
            }
            _ => {}
        }
    }
}

/// Whether a node is more than room for what stands in it.
fn is_seen(node: &Node) -> bool {
    let is_room = matches!(
        node.kind,
        Kind::Nothing
            | Kind::Newer
            | Kind::Region { .. }
            | Kind::Added
            | Kind::Titled { .. }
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

/// The keys of the views that stand there and are about what they stand in now, the outer one's
/// first. One that takes no room has none.
pub(crate) struct Keys;

impl Goes for Keys {
    fn comes_to<'d>(
        &mut self,
        ui: &Ui,
        d: &mut Drawer<'d, '_>,
        (node, id): (&'d Node, Id),
        width: f32,
    ) -> bool {
        let is_there =
            !d.stage.is_resting() && (d.high(ui, node, id, width) > 0.0 || d.gives_way(ui, node));
        menus::keys(&mut d.stage, ui, &node.look.menu, is_there);
        menus::picked(d);
        is_there
    }

    fn sees<'d>(&mut self, ui: &Ui, d: &mut Drawer<'d, '_>, node: &'d Node) {
        menus::page_keys(d, ui, node);
        menus::picked(d);
    }
}
