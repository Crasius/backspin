//! Areas of the app, and the regions of add-ons: what stands beside, around and instead of what is
//! there, drawn as one.
//!
//! The app draws a part of itself through [`show`] and says with a [`Surface`] how high it likes to
//! be and how it is drawn. Nobody stands in most areas: then the surface draws at once, and all it
//! cost is one look into a map. Else, from the outside in:
//!
//! ```text
//! what stands around it, the last add-on's outermost
//!   the replacement the user picked, else the surface     | what stands beside it
//! ```
//!
//! - **A frame begins with who is there.** That and what each shows is found out once a frame for
//!   each place an area stands in, at the width it has there (`composed`). A page that lays itself
//!   out by it asks before it draws ([`resolve`]), then takes the keys of all that is there
//!   ([`keys`], `walk`), and only then its own. Nobody asks who could be there, or who was.
//! - **A step at a time.** The tree of an add-on is walked as every view is; when the walk reaches
//!   its `original()`, the next step inward is drawn there. So what a tree draws after its original
//!   lies over it, for the eye and for the pointer.
//! - **There is always something.** A step whose add-on has not answered, stopped, or shows nothing
//!   that can be drawn is not there in that frame (`Places::stands_now`). One that stands around
//!   something in which that is not there would make it disappear, which only the user decides: it
//!   is not there either. What counts is what is there in the end, with all its regions filled.
//! - **Only painted** is a view about the clip before, for the moment until its add-on has answered
//!   about this one, and everything in it, the app's own parts too: it takes no hand, no key and no
//!   focus. What is behind its "More" rests with it.
//! - **The areas inside** ([`area`]): a view around or instead of an area
//!   can put those that lie in it anywhere, once each. They are drawn by the same rules. A name the
//!   app does not know draws nothing.
//! - **What a replacement leaves out** and other add-ons stand in is found behind a quiet button at
//!   its end (`more`).
//! - A region an add-on opens is the same, with that add-on's own tree as the surface (`region`).
//! - **How the others stand to each other** is said by the add-on whose region it is, and by the one
//!   that shows an area its own way (`arranged`).

mod arranged;
mod besides;
mod composed;
mod more;
pub(crate) mod nest;
pub(crate) mod region;
#[cfg(test)]
mod tests;
mod walk;

use std::iter::once;
use std::ops::Deref;
use std::rc::Rc;

use backspin_contract::area::{self, Side};
use backspin_contract::link::About;
use backspin_contract::view::Node;
use bsp_view::{Id, Size};
use egui::{Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2, vec2};
use ui_theme::surfaces;
use ui_theme::theme::tokens;
use ui_theme::theme::{self, Palette};

pub use arranged::Arranger;
pub(crate) use arranged::Guests;
pub(crate) use composed::{Composition, Level, is_for};
pub use composed::{Held, SeenIn};
pub use walk::Walk;
pub(crate) use walk::{Keys, Pressed, Seen};

use crate::painter::{Drawer, Hand, OneView, Painter, Paints, Room, seen, whole_id};
use crate::places::{Added, Here};
use crate::stage::{eid, scrolling};
use nest::Nest;

/// What the app draws in its areas itself.
pub trait Surface {
    /// How high the app's own `area` likes to be at `width`; for one that takes the room there is,
    /// where it has to stand among others.
    fn high(&mut self, ui: &Ui, painter: &mut Painter<'_>, area: &str, width: f32) -> f32;

    /// Draws it into `rect`. Every part of it that is an area itself is drawn with [`show`].
    fn draw(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, area: &str, rect: Rect);

    /// Goes with `walk` through the areas it draws in its own `area` now, which is so wide: each with
    /// [`Walk::area`], at the width [`Self::draw`] gives it.
    fn walk(
        &mut self,
        _ui: &Ui,
        _painter: &mut Painter<'_>,
        (_area, _width): (&str, f32),
        _walk: &mut Walk<'_>,
    ) {
    }

    /// Whether it takes the room there is.
    fn fills(&mut self, _: &Ui, _: &mut Painter<'_>, area: &str) -> bool {
        area::named(area).is_some_and(|own| own.fills)
    }

    /// Whether it draws `area`: what an add-on puts somewhere can be from another Backspin.
    fn knows(&self, area: &str) -> bool {
        area::named(area).is_some()
    }

    /// The areas that lie in `area` and that it draws.
    fn areas(&self, area: &str) -> Vec<String> {
        let inside = area::named(area).into_iter().flat_map(area::AppArea::inside);
        inside.map(|own| own.name.to_owned()).collect()
    }

    /// What `area`, which lies in this one, is about, where that is something else.
    fn about(&self, _area: &str) -> Option<Subject> {
        None
    }

    /// What add-ons have in `area` now by an older way than an area ([`Held`]). While that stands
    /// elsewhere ([`Painter::has_moved`]) it draws `area` without it.
    fn held(&self, _area: &str) -> Vec<Held> {
        Vec::new()
    }

    /// The add-on that says how those beside what is in `area` stand to each other.
    fn arranger(&self, _area: &str) -> Option<Arranger<'_>> {
        None
    }
}

/// What an area is about, and the game of that.
pub type Subject = (About, Option<String>);

/// An area in this frame.
#[derive(Clone, Copy, Debug)]
pub struct Spot<'a> {
    /// `backspin/player`
    pub area: &'a str,
    pub about: &'a About,
    /// The game that is about, for what is there for one game alone.
    pub game: Option<&'a str>,
}

impl<'a> Spot<'a> {
    /// Another area about the same.
    #[must_use]
    pub const fn at(self, area: &'a str) -> Self {
        Self { area, ..self }
    }

    pub(crate) fn subject(self) -> Subject {
        (self.about.clone(), self.game.map(str::to_owned))
    }
}

/// Draws an area with everybody who stands in it into `rect`.
pub fn show(
    ui: &mut Ui,
    painter: &mut Painter<'_>,
    surface: &mut dyn Surface,
    spot: Spot<'_>,
    rect: Rect,
) {
    match painter.places.here(spot.area) {
        None => scoped(ui, spot.area, rect, |ui| surface.draw(ui, painter, spot.area, rect)),
        Some(here) => {
            let at = At::of_the_app(ui, painter, spot);
            at.stands(ui, painter, surface, (&here, rect.width()), |ui, mut own, painter| {
                own.draw(ui, painter, rect);
            });
        }
    }
}

/// How high an area with everybody who stands in it likes to be at `width`.
pub fn high(
    ui: &Ui,
    painter: &mut Painter<'_>,
    surface: &mut dyn Surface,
    spot: Spot<'_>,
    width: f32,
) -> f32 {
    match painter.places.here(spot.area) {
        None => surface.high(ui, painter, spot.area, width),
        Some(here) => {
            let at = At::of_the_app(ui, painter, spot);
            at.stands(ui, painter, surface, (&here, width), |ui, mut own, painter| {
                own.high(ui, painter, width)
            })
        }
    }
}

/// Does `then` in the scope all of the app's own `area` is drawn in. It is the same whoever stands
/// around the area, so what the user is in the middle of in it goes on when an add-on comes or goes.
/// A page that draws an area nobody stands in without [`show`] draws it in this. It lies in `rect`,
/// which is marked ([`surfaces::area`]).
pub fn scoped<R>(ui: &mut Ui, area: &str, rect: Rect, then: impl FnOnce(&mut Ui) -> R) -> R {
    surfaces::mark_area(ui, area, rect);
    scope(ui, area, then)
}

/// [`scoped`] for an area that is as large as `draw` says it became.
pub fn scoped_as_drawn(ui: &mut Ui, area: &str, draw: impl FnOnce(&mut Ui) -> Rect) -> Rect {
    let rect = scope(ui, area, draw);
    surfaces::mark_area(ui, area, rect);
    rect
}

fn scope<R>(ui: &mut Ui, area: &str, then: impl FnOnce(&mut Ui) -> R) -> R {
    let id = egui::Id::unique(("area of the app", area));
    let own = UiBuilder::new().scope_id(id).max_rect(ui.max_rect());
    then(&mut ui.new_child(own))
}

/// Who stands in an area now, as it is drawn in this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stood {
    pub is_replaced: bool,
    pub is_wrapped: bool,
    pub has_beside: bool,
}

impl Stood {
    pub const fn is_any(self) -> bool {
        self.is_replaced || self.is_wrapped || self.has_beside
    }
}

/// Who stands in an area that is `width` wide in this frame, for a page that draws something else
/// around it then.
pub fn resolve(
    ui: &Ui,
    painter: &mut Painter<'_>,
    surface: &mut dyn Surface,
    spot: Spot<'_>,
    width: f32,
) -> Stood {
    let Some(here) = painter.places.here(spot.area) else { return Stood::default() };
    let at = At::of_the_app(ui, painter, spot);
    let own = Composition::of(ui, painter, &*surface, (&at, &here), width);
    Stood {
        is_replaced: own.instead.is_some(),
        is_wrapped: !own.around.is_empty(),
        has_beside: own.has_beside(),
    }
}

/// Whose view stands instead of what is in an area that is `width` wide, for a page that names what
/// it puts around that.
pub fn instead(
    ui: &Ui,
    painter: &mut Painter<'_>,
    surface: &mut dyn Surface,
    spot: Spot<'_>,
    width: f32,
) -> Option<Rc<Added>> {
    let here = painter.places.here(spot.area)?;
    let at = At::of_the_app(ui, painter, spot);
    let own = Composition::of(ui, painter, &*surface, (&at, &here), width);
    own.instead.as_ref().map(|level| Rc::clone(&level.added))
}

/// Does what the user pressed the keys for of the views in an area and in what lies in it: they work
/// in the whole area. Called when the area is laid out, before the app takes its own.
pub fn keys(
    ui: &Ui,
    painter: &mut Painter<'_>,
    surface: &mut dyn Surface,
    spot: Spot<'_>,
    width: f32,
) {
    Walk { by: &mut Keys }.area(ui, painter, surface, spot, width);
}

/// How the app looks in this frame, and when it is, in seconds.
#[derive(Clone, Copy)]
pub(crate) struct Now {
    palette: Palette,
    time: f64,
}

impl Now {
    pub fn of(ui: &Ui) -> Self {
        Self { palette: theme::palette(ui.ctx()), time: ui.input(|input| input.time) }
    }
}

/// An area or a region where it stands in this frame.
pub(crate) struct At<'a> {
    pub spot: Spot<'a>,
    /// What the state of the views in it hangs on.
    id: Id,
    /// What lies around it.
    nest: Nest,
    now: Now,
    /// Where something stands beside what is in it, and how far from it.
    side: Side,
    gap: f32,
    /// Whether the app's own takes the room there is, so the area does not grow with what stands
    /// in it.
    fills: bool,
}

impl<'a> At<'a> {
    fn of_the_app(ui: &Ui, painter: &Painter<'_>, spot: Spot<'a>) -> Self {
        let nest = painter.nest.clone().unwrap_or_default();
        Self::inside(Now::of(ui), spot, nest.rooted(spot.area))
    }

    /// The area at `spot` where a view that stands at `outer` puts it.
    fn lies_in(outer: &At<'_>, spot: Spot<'a>) -> Self {
        let at = Self::inside(outer.now, spot, outer.nest.clone());
        // An area of the app is the same place whoever puts it somewhere. A region of an add-on may
        // stand on the page once for each match.
        let id = if area::is_the_apps(spot.area) { at.id } else { outer.id.with(spot.area) };
        Self { id, ..at }
    }

    /// An area of the app with `nest` around it.
    fn inside(now: Now, spot: Spot<'a>, nest: Nest) -> Self {
        let own = area::named(spot.area);
        let side = own.and_then(|own| own.beside).unwrap_or(Side::Below);
        let id = Id::of(("area", spot.area));
        let at = Self::new(now, spot, (id, nest), (side, tokens::SPACE_S));
        Self { fills: own.is_some_and(|own| own.fills), ..at }
    }

    fn new(now: Now, spot: Spot<'a>, (id, nest): (Id, Nest), (side, gap): (Side, f32)) -> Self {
        Self { spot, id, nest, now, side, gap, fills: false }
    }

    /// Does `then` at the outermost step of the area, which is `width` wide.
    fn stands<U: Deref<Target = Ui>, R>(
        &self,
        ui: U,
        painter: &mut Painter<'_>,
        surface: &mut dyn Surface,
        (here, width): (&Here, f32),
        then: impl FnOnce(U, Stand<'_>, &mut Painter<'_>) -> R,
    ) -> R {
        let own = Composition::of(&ui, painter, surface, (self, here), width);
        then(ui, Stand::new(surface, self, &own), painter)
    }

    fn id_of(&self, level: &Level) -> Id {
        let own = (&level.added.addon, &level.added.contribution.id, level.about());
        whole_id(self.id.with(own), level.node())
    }
}

/// What a view stands around or instead of: the step its `original()` is.
pub(crate) struct Stand<'a> {
    surface: &'a mut dyn Surface,
    at: &'a At<'a>,
    own: &'a Composition,
    next: Next,
    /// The view it stands in, unless it is the outermost step.
    of: Option<&'a Level>,
}

/// The steps of an area from the outside in.
#[derive(Clone, Copy, Debug)]
enum Next {
    /// The view at this place among those around it; after the last one, what they stand around.
    Around(usize),
    /// What was there before all add-ons.
    Surface,
}

impl<'a> Stand<'a> {
    /// The outermost step.
    fn new(surface: &'a mut dyn Surface, at: &'a At<'a>, own: &'a Composition) -> Self {
        Self { surface, at, own, next: Next::Around(0), of: None }
    }
}

impl Stand<'_> {
    /// The same for a shorter while.
    fn again(&mut self) -> Stand<'_> {
        Stand { of: self.of, ..self.then(self.next) }
    }

    fn then(&mut self, next: Next) -> Stand<'_> {
        Stand { surface: &mut *self.surface, at: self.at, own: self.own, next, of: None }
    }

    /// The same as what `level` stands around.
    fn in_view<'s>(&'s mut self, level: &'s Level) -> Stand<'s> {
        Stand { of: Some(level), ..self.again() }
    }

    pub fn draw(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, rect: Rect) {
        let own = self.own;
        match self.next {
            Next::Around(step) => match own.around.get(step) {
                Some(level) => self.then(Next::Around(step + 1)).view(ui, painter, level, rect),
                None => self.middle(ui, painter, rect),
            },
            Next::Surface => {
                let (area, mut painter) = (self.at.spot.area, painter.inside(&own.nest));
                scoped(ui, area, rect, |ui| self.surface.draw(ui, &mut painter, area, rect));
            }
        }
    }

    pub fn high(&mut self, ui: &Ui, painter: &mut Painter<'_>, width: f32) -> f32 {
        let own = self.own;
        let is_known = painter.paints != Paints::Nothing;
        match self.next {
            Next::Around(step) => own.height((step, width), is_known, || {
                if let Some(level) = own.around.get(step) {
                    self.then(Next::Around(step + 1)).view_high(ui, painter, level, width)
                } else {
                    self.middle_high(ui, painter, width)
                }
            }),
            Next::Surface => {
                let mut painter = painter.inside(&own.nest);
                self.surface.high(ui, &mut painter, self.at.spot.area, width)
            }
        }
    }

    /// Whether this step takes the room there is.
    pub fn fills(&mut self, ui: &Ui, painter: &mut Painter<'_>) -> bool {
        let own = self.own;
        let (level, next) = match self.next {
            Next::Around(step) => match own.around.get(step) {
                Some(level) => (Some(level), Next::Around(step + 1)),
                None => (own.instead.as_ref(), Next::Surface),
            },
            Next::Surface => (None, Next::Surface),
        };
        let mut then = self.then(next);
        match level {
            Some(level) => then.ask(ui, painter, (level, 0.0), |d, node, _| d.gives_way(ui, node)),
            None => then.surface.fills(ui, &mut painter.inside(&own.nest), then.at.spot.area),
        }
    }

    /// Goes with `walk` through all that is drawn at this step, which is `width` wide.
    pub fn walk(&mut self, ui: &Ui, painter: &mut Painter<'_>, width: f32, walk: &mut Walk<'_>) {
        let own = self.own;
        match self.next {
            Next::Around(step) => match own.around.get(step) {
                Some(level) => {
                    self.then(Next::Around(step + 1)).walk_view(ui, painter, (level, width), walk);
                }
                None => self.walk_middle(ui, painter, width, walk),
            },
            Next::Surface => {
                let area = (self.at.spot.area, width);
                self.surface.walk(ui, &mut painter.inside(&own.nest), area, walk);
            }
        }
    }

    fn walk_middle(&mut self, ui: &Ui, painter: &mut Painter<'_>, width: f32, walk: &mut Walk<'_>) {
        let (at, composed) = (self.at, self.own);
        let (own, beside) = besides::widths(ui, painter, self, width);
        match &composed.instead {
            Some(level) => {
                self.then(Next::Surface).walk_view(ui, painter, (level, own), walk);
                if !level.is_resting() {
                    more::go(ui, painter, self, walk);
                }
            }
            None => self.then(Next::Surface).walk(ui, painter, own, walk),
        }
        besides::arranged(painter, self, |d, (node, id)| {
            d.begin(ui, node, id, width);
            walk.tree(ui, d, once((node, id)), width);
        });
        if besides::more_high(composed) > 0.0 {
            more::go(ui, painter, self, walk);
        }
        for ((_, shown), width) in composed.beside.iter().zip(beside) {
            let Ok(level) = shown else {
                walk.by.reads();
                continue;
            };
            let look = (at.now.palette, at.id_of(level));
            ask_view(ui, &mut painter.borrowed(), (level, look), width, |d, node, id| {
                walk.view(ui, d, (node, id), width);
            });
        }
    }

    /// Goes to the view of `level`, whose original this step is.
    fn walk_view(
        &mut self,
        ui: &Ui,
        painter: &mut Painter<'_>,
        (level, width): (&Level, f32),
        walk: &mut Walk<'_>,
    ) {
        self.ask(ui, painter, (level, width), |d, node, id| walk.view(ui, d, (node, id), width));
    }

    /// What all that is around stands around, and what stands beside it. Where they are higher than
    /// their room and nothing of those beside it would be seen, all of it scrolls.
    fn middle(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, rect: Rect) {
        let split = besides::split(ui, painter, self, rect);
        if split.high <= rect.height() {
            return self.halves(ui, painter, &split);
        }
        let id = eid(self.at.id);
        ui_widgets::within(ui, rect, |ui| {
            let area = ScrollArea::vertical().id_salt(id).auto_shrink(false);
            let own = scrolling::known(ui, id);
            scrolling::show_carried(area, ui, (own, false), |ui| {
                let size = vec2(rect.width(), split.high);
                let (room, _) = ui.allocate_exact_size(size, Sense::hover());
                self.halves(ui, painter, &split.moved(room.min - rect.min));
            });
        });
    }

    /// The replacement or the surface, and what stands beside it.
    fn halves(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, split: &besides::Split) {
        let composed = self.own;
        let own = split.own;
        match &composed.instead {
            Some(level) => {
                let more = if composed.left_out.is_empty() { 0.0 } else { more::HEIGHT };
                let top = own.with_max_y((own.bottom() - more).max(own.top()));
                self.then(Next::Surface).view(ui, painter, level, top);
                if more > 0.0 {
                    let is_resting = level.is_resting();
                    more::show(ui, painter, self, (own.with_min_y(top.bottom()), is_resting));
                }
            }
            None => self.then(Next::Surface).draw(ui, painter, own),
        }
        besides::draw(ui, painter, self, &split.beside);
        let more = besides::more_high(composed);
        if let Some(last) = split.beside.last().filter(|_| more > 0.0) {
            more::show(ui, painter, self, (last.with_min_y(last.bottom() - more), false));
        }
    }

    fn middle_high(&mut self, ui: &Ui, painter: &mut Painter<'_>, width: f32) -> f32 {
        let beside = besides::sizes(ui, painter, self, width);
        let own = self.inmost_high(ui, painter, beside.left(width));
        beside.high(own)
    }

    /// The height of what others stand beside: the replacement with its "More", or the surface.
    fn inmost_high(&mut self, ui: &Ui, painter: &mut Painter<'_>, width: f32) -> f32 {
        let composed = self.own;
        match &composed.instead {
            Some(level) => {
                let more = if composed.left_out.is_empty() { 0.0 } else { more::HEIGHT };
                self.then(Next::Surface).view_high(ui, painter, level, width) + more
            }
            None => self.then(Next::Surface).high(ui, painter, width),
        }
    }

    /// Draws the view of `level`, whose original this step is.
    fn view(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, level: &Level, rect: Rect) {
        let at = self.at;
        draw_view(ui, &mut painter.standing(Some(self.in_view(level))), (level, at), rect);
    }

    fn view_high(&mut self, ui: &Ui, painter: &mut Painter<'_>, level: &Level, width: f32) -> f32 {
        self.ask(ui, painter, (level, width), |d, node, id| d.high(ui, node, id, width))
    }

    /// Asks the view of `level`, whose original this step is, how it is at this width.
    fn ask<R: Default>(
        &mut self,
        ui: &Ui,
        painter: &mut Painter<'_>,
        (level, width): (&Level, f32),
        ask: impl for<'d, 'p> FnOnce(&mut Drawer<'d, 'p>, &'d Node, Id) -> R,
    ) -> R {
        let look = (self.at.now.palette, self.at.id_of(level));
        ask_view(ui, &mut painter.standing(Some(self.in_view(level))), (level, look), width, ask)
    }
}

/// Draws a view in the whole of `rect`; one that is higher and does not scroll in itself scrolls.
fn draw_view(ui: &mut Ui, painter: &mut Painter<'_>, (level, at): (&Level, &At<'_>), rect: Rect) {
    let Some(node) = level.node() else { return };
    let (added, about, nest) = (&*level.added, level.about(), level.nest.clone());
    let is_resting = level.is_resting();
    painter.places.was_drawn(at.id, level);
    level.put.borrow_mut().clear();
    if is_resting {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(crate::places::STANDS));
    }
    let id = at.id_of(level);
    ui_widgets::within(ui, rect, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let own = OneView {
            added,
            about,
            node,
            row: None,
            nest,
            id,
            room: Room::Given,
            is_page: false,
            is_resting,
        };
        painter.nested(ui, own);
    });
}

fn ask_view<R: Default>(
    ui: &Ui,
    painter: &mut Painter<'_>,
    (level, look): (&Level, (Palette, Id)),
    width: f32,
    ask: impl for<'d, 'p> FnOnce(&mut Drawer<'d, 'p>, &'d Node, Id) -> R,
) -> R {
    let Some(node) = level.node() else { return R::default() };
    let own = (&*level.added, level.about(), node);
    let mut d = Hand::view(painter, own, look, level.nest.clone());
    d.stage.rests(level.is_resting());
    d.stage.place = Size::new(width, seen(ui).y);
    d.begin(ui, node, look.1, width);
    ask(&mut d, node, look.1)
}
