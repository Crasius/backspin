//! A walk through everything that really stands somewhere in this frame, from the outside in: the
//! views, the nodes that take room in them, and what the app draws between them.
//!
//! It is how a frame begins. The same walk finds out whether a view holds what it stands around,
//! before that view counts at all ([`There`]), whom an arrangement of an add-on's own really shows,
//! and then takes the keys of what is there ([`Keys`]): before the app takes its own, and before
//! anything is drawn. It goes by the composition the drawing goes by, so a part that was replaced,
//! one whose condition says no, and what is behind a line that is closed are nowhere on its way.
//!
//! **What is behind a closed line or a tab** is not there, and still has its place: the user opens it
//! where it stands. So the walk names such a line ([`Goes::passes`]), and "More" does not offer
//! what is in it.

use std::iter::once;

use backspin_contract::area::is_inside;
use backspin_contract::link::About;
use backspin_contract::view::{Kind, Node};
use bsp_view::Id;
use egui::Ui;

use super::arranged::{Arranged, Arranger};
use super::composed::Level;
use super::{At, Spot, Surface, ask_view, region};
use crate::controls::menus;
use crate::nodes::items;
use crate::painter::{Drawer, Painter, Paints, clicks};
use crate::places::Added;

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

    /// Whether to go into the views of those an add-on arranges.
    fn asks_guests(&self) -> bool {
        true
    }

    /// A node of the view it is in.
    fn sees<'d>(&mut self, ui: &Ui, d: &mut Drawer<'d, '_>, node: &'d Node);

    /// The line that stands for a view that is not shown, or a view it does not go into.
    fn reads(&mut self) {}

    /// A closed line, with what is behind it.
    fn passes(&mut self, _: &Node) {}

    /// A node for what the view stands around, or for the others, while nobody knows yet what that
    /// is; it is so wide.
    fn stops_at(&mut self, _: &Node, _width: f32) {}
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
                if !region::walk(d, ui, (node, id), self) {
                    return false;
                }
                self.by.sees(ui, d, node);
                let is_closed = items::is_folded(d, ui, node, id);
                if is_closed {
                    region::passes(d, node);
                    self.by.passes(node);
                }
                !is_closed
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
    /// How wide its place for the others is, where it has one.
    pub added: Option<f32>,
    /// What the user finds in it behind a closed line or a tab.
    pub behind: Behind,
}

/// What of the original somebody has to open first, where it stands.
#[derive(Debug, Default)]
pub(super) struct Behind {
    pub has_original: bool,
    pub areas: Vec<String>,
}

impl Behind {
    pub fn holds(&mut self, node: &Node) {
        self.has_original |= node.holds_original();
        self.areas.extend(node.regions().into_iter().map(|(name, _)| name.to_owned()));
    }
}

impl<'s> There<'s> {
    /// Nothing so far, in `area`.
    pub fn nothing(surface: &'s dyn Surface, area: &'s str) -> Self {
        let (has_original, has_own, areas, added) = (false, false, Vec::new(), None);
        Self { surface, area, has_original, has_own, areas, added, behind: Behind::default() }
    }

    /// Of `level`, in an area that is `width` wide.
    pub fn of(
        ui: &Ui,
        painter: &mut Painter<'_>,
        surface: &'s dyn Surface,
        (at, level): (&At<'s>, &Level),
        width: f32,
    ) -> Self {
        let mut own = Self::nothing(surface, at.spot.area);
        let mut walk = Walk { by: &mut own };
        let mut painter = Painter { paints: Paints::Nothing, ..painter.borrowed() };
        let look = (at.now.palette, at.id_of(level));
        ask_view(ui, &mut painter, (level, look), width, |d, node, id| {
            walk.tree(ui, d, once((node, id)), width);
        });
        own
    }

    /// Goes on in what `by` makes of the others at the place `at`, `width` wide: what it puts there
    /// of its own counts as well, and `own` knows then whom the user finds in it.
    pub fn goes_on(
        &mut self,
        ui: &Ui,
        painter: &mut Painter<'_>,
        (at, own): (&At<'_>, &Arranged),
        by: &Arranger<'_>,
        width: f32,
    ) {
        if !own.is_to_be_seen() {
            self.has_own = true;
            return;
        }
        self.behind.has_original |= own.behind.has_original;
        self.behind.areas.extend_from_slice(&own.behind.areas);
        let mut walk = Walk { by: self };
        let mut painter = Painter { paints: Paints::Nothing, ..painter.borrowed() };
        own.ask(&mut painter, by, (at, None), |d, (node, id)| {
            d.begin(ui, node, id, width);
            walk.tree(ui, d, once((node, id)), width);
        });
    }

    pub const fn is_something(&self) -> bool {
        self.has_original || self.has_own || !self.areas.is_empty()
    }
}

impl Goes for There<'_> {
    /// What they stand around is not what this one does.
    fn asks_guests(&self) -> bool {
        false
    }

    fn sees<'d>(&mut self, _: &Ui, _: &mut Drawer<'d, '_>, node: &'d Node) {
        self.has_own |= is_seen(node);
    }

    fn reads(&mut self) {
        self.has_own = true;
    }

    fn passes(&mut self, node: &Node) {
        self.behind.holds(node);
    }

    fn stops_at(&mut self, node: &Node, width: f32) {
        match &node.kind {
            Kind::Original => self.has_original = true,
            Kind::Region { name, .. } if is_inside(name, self.area) && self.surface.knows(name) => {
                self.areas.push(name.clone());
            }
            Kind::Added => _ = self.added.get_or_insert(width),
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
            | Kind::Sheet(_)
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

/// Tells somebody of every node there is, and whose it is.
pub(crate) struct Seen<'l>(pub &'l mut dyn FnMut(&Added, &About, &Node));

impl Goes for Seen<'_> {
    fn sees<'d>(&mut self, _: &Ui, d: &mut Drawer<'d, '_>, node: &'d Node) {
        (self.0)(d.stage.added, d.stage.about, node);
    }
}

/// Has each node clicked of which somebody says that its key was pressed, and each of its tools. One that
/// cannot be used, for itself or for what it stands in, leaves its key to others, and so does one of an add-on
/// that does not run.
pub(crate) struct Pressed<'l>(pub &'l mut dyn FnMut(&Node) -> bool);

impl Goes for Pressed<'_> {
    fn sees<'d>(&mut self, ui: &Ui, d: &mut Drawer<'d, '_>, node: &'d Node) {
        if d.stage.run().is_none() || !d.is_usable(node) {
            return;
        }
        let is_open = |own: &&Node| own.look.disabled_because.is_none();
        for own in once(node).chain(&node.tools).filter(is_open) {
            if (self.0)(own) {
                clicks(d, ui, own);
            }
        }
    }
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
            d.stage.run().is_some() && (d.high(ui, node, id, width) > 0.0 || d.gives_way(ui, node));
        menus::keys(&mut d.stage, ui, &node.look.menu, is_there);
        menus::picked(d);
        is_there
    }

    fn sees<'d>(&mut self, ui: &Ui, d: &mut Drawer<'d, '_>, node: &'d Node) {
        menus::page_keys(d, ui, node);
        menus::picked(d);
    }
}
