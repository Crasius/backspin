//! Areas of the app, and the regions of add-ons: what stands beside, around and instead of what is
//! there, drawn as one.
//!
//! The app draws a part of itself through [`show`] and says with a [`Surface`] how high it likes to
//! be and how it is drawn. Nobody stands in most areas: then the surface draws at once, into the
//! same `Ui`, and all it cost is one look into a map. Else, from the outside in:
//!
//! ```text
//! what stands around it, the last add-on's outermost
//!   the replacement the user picked, else the surface     | what stands beside it
//! ```
//!
//! - **A step at a time.** The tree of an add-on is walked as every view is; when the walk reaches
//!   its `original()`, the next step inward is drawn there. So what a tree draws after its original
//!   lies over it, for the eye and for the pointer.
//! - **There is always something.** A step whose add-on has not answered, stopped, or shows nothing
//!   that can be drawn is not there in that frame ([`Places::stands_now`]). One that stands around
//!   something without holding it would make it disappear, which only the user decides: it is not
//!   there either.
//! - **The areas inside** ([`area`](backspin_contract::area)): a view around or instead of an area
//!   can put those that lie in it anywhere, once each. They are drawn by the same rules.
//! - **What a replacement leaves out** and other add-ons stand in is found behind a quiet button at
//!   its end ([`more`]).
//! - A region an add-on opens is the same, with that add-on's own tree as the surface ([`region`]).

mod besides;
mod levels;
mod more;
pub(crate) mod nest;
pub(crate) mod region;
#[cfg(test)]
mod tests;

use backspin_contract::area::{self, Side};
use backspin_contract::link::About;
use backspin_contract::view::Node;
use bsp_view::{Id, Size};
use egui::{Rect, Ui, Vec2};
use ui_theme::theme::tokens;
use ui_theme::theme::{self, Palette};

use crate::painter::{Drawer, Hand, OneView, Painter, Room, seen};
use crate::places::{Added, Here};
use levels::{Level, Levels, is_for};
use nest::Nest;

/// What the app draws in its areas itself.
pub trait Surface {
    /// How high the app's own `area` likes to be at `width`; for one that takes the room there is,
    /// where it has to stand among others.
    fn high(&mut self, ui: &Ui, painter: &mut Painter<'_>, area: &str, width: f32) -> f32;

    /// Draws it into `rect`. Every part of it that is an area itself is drawn with [`show`].
    fn draw(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, area: &str, rect: Rect);

    /// Whether it takes the room there is.
    fn fills(&mut self, _: &Ui, _: &mut Painter<'_>, area: &str) -> bool {
        area::named(area).is_some_and(|own| own.fills)
    }

    /// What `area`, which lies in this one, is about, where that is something else.
    fn about(&self, _area: &str) -> Option<About> {
        None
    }
}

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
        None => surface.draw(ui, painter, spot.area, rect),
        Some(here) => {
            let at = At::of_the_app(ui, painter, spot);
            at.stands(painter, surface, &here, |mut own, painter| own.draw(ui, painter, rect));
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
            at.stands(painter, surface, &here, |mut own, painter| own.high(ui, painter, width))
        }
    }
}

/// The areas somebody stands in, among `area` and those in it: a page with many of them asks once
/// and draws the others itself.
pub fn taken(painter: &Painter<'_>, area: &str) -> Vec<String> {
    painter.places.taken(area)
}

/// Whether the replacement the user picked stands in an area now, for a page that draws something
/// else around it then.
pub fn is_replaced(ui: &Ui, painter: &Painter<'_>, spot: Spot<'_>) -> bool {
    let (places, now) = (painter.places, ui.input(|input| input.time));
    let is_there = |added: &Added| {
        let seen = places.stands_now(added, spot.about, now).filter(|_| is_for(added, spot.game));
        seen.is_some_and(|seen| levels::view(&seen.content).is_some())
    };
    places.here(spot.area).is_some_and(|here| here.instead.iter().any(|added| is_there(added)))
}

/// The keys of the views that stand in an area and in what lies in it: they work in the whole
/// area. Called before the app takes its own.
pub fn keys(ui: &Ui, painter: &mut Painter<'_>, spot: Spot<'_>) {
    let places = painter.places;
    let inside = places.inside(spot.area).into_iter().map(|(_, here)| here);
    let all: Vec<_> = places.here(spot.area).into_iter().chain(inside).collect();
    for here in all {
        let drawn = here.around.iter().chain(&here.instead).chain(&here.beside);
        for added in drawn.filter(|added| is_for(added, spot.game)) {
            painter.keys(ui, added, spot.about);
        }
    }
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
        Self::inside(Now::of(ui), spot, Nest::new(painter.levels))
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

    /// Does `then` at the outermost step of the area.
    fn stands<R>(
        &self,
        painter: &mut Painter<'_>,
        surface: &mut dyn Surface,
        here: &Here,
        then: impl FnOnce(Stand<'_>, &mut Painter<'_>) -> R,
    ) -> R {
        let levels = Levels::of(painter.places, surface, self, here);
        then(Stand { surface, at: self, levels: &levels, next: Next::Around(0) }, painter)
    }

    fn id_of(&self, level: &Level) -> Id {
        let own = (&level.added.addon, &level.added.contribution.id, level.about());
        self.id.with(own)
    }
}

/// What a view stands around or instead of: the step its `original()` is.
pub(crate) struct Stand<'a> {
    surface: &'a mut dyn Surface,
    at: &'a At<'a>,
    levels: &'a Levels,
    next: Next,
}

/// The steps of an area from the outside in.
#[derive(Clone, Copy, Debug)]
enum Next {
    /// The view at this place among those around it; after the last one, what they stand around.
    Around(usize),
    /// What was there before all add-ons.
    Surface,
}

impl Stand<'_> {
    /// The same for a shorter while.
    fn again(&mut self) -> Stand<'_> {
        self.then(self.next)
    }

    fn then(&mut self, next: Next) -> Stand<'_> {
        Stand { surface: &mut *self.surface, at: self.at, levels: self.levels, next }
    }

    pub fn draw(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, rect: Rect) {
        let levels = self.levels;
        match self.next {
            Next::Around(step) => match levels.around.get(step) {
                Some(level) => self.then(Next::Around(step + 1)).view(ui, painter, level, rect),
                None => self.middle(ui, painter, rect),
            },
            Next::Surface => {
                let mut painter = painter.deep(levels.depth);
                self.surface.draw(ui, &mut painter, self.at.spot.area, rect);
            }
        }
    }

    pub fn high(&mut self, ui: &Ui, painter: &mut Painter<'_>, width: f32) -> f32 {
        let levels = self.levels;
        match self.next {
            Next::Around(step) => match levels.around.get(step) {
                Some(level) => {
                    self.then(Next::Around(step + 1)).view_high(ui, painter, level, width)
                }
                None => self.middle_high(ui, painter, width),
            },
            Next::Surface => {
                let mut painter = painter.deep(levels.depth);
                self.surface.high(ui, &mut painter, self.at.spot.area, width)
            }
        }
    }

    /// Whether this step takes the room there is.
    pub fn fills(&mut self, ui: &Ui, painter: &mut Painter<'_>) -> bool {
        let levels = self.levels;
        let (level, next) = match self.next {
            Next::Around(step) => match levels.around.get(step) {
                Some(level) => (Some(level), Next::Around(step + 1)),
                None => (levels.instead.as_ref(), Next::Surface),
            },
            Next::Surface => (None, Next::Surface),
        };
        let mut then = self.then(next);
        match level {
            Some(level) => then.ask(ui, painter, (level, 0.0), |d, node, _| d.gives_way(ui, node)),
            None => then.surface.fills(ui, &mut painter.deep(levels.depth), then.at.spot.area),
        }
    }

    /// What all that is around stands around: the replacement or the surface, and what stands
    /// beside it.
    fn middle(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, rect: Rect) {
        let (own, beside) = besides::split(ui, painter, (self.at, self.levels), rect);
        let levels = self.levels;
        match &levels.instead {
            Some(level) => {
                let more = if levels.left_out.is_empty() { 0.0 } else { more::HEIGHT };
                let top = own.with_max_y(own.bottom() - more);
                self.then(Next::Surface).view(ui, painter, level, top);
                if more > 0.0 {
                    more::show(ui, painter, self, own.with_min_y(top.bottom()));
                }
            }
            None => self.then(Next::Surface).draw(ui, painter, own),
        }
        besides::draw(ui, painter, (self.at, self.levels), &beside);
    }

    fn middle_high(&mut self, ui: &Ui, painter: &mut Painter<'_>, width: f32) -> f32 {
        let levels = self.levels;
        let beside = besides::sizes(ui, painter, (self.at, levels), width);
        let width = beside.left(width);
        let own = match &levels.instead {
            Some(level) => {
                let more = if levels.left_out.is_empty() { 0.0 } else { more::HEIGHT };
                self.then(Next::Surface).view_high(ui, painter, level, width) + more
            }
            None => self.then(Next::Surface).high(ui, painter, width),
        };
        beside.high(own)
    }

    /// Draws the view of `level`, whose original this step is.
    fn view(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, level: &Level, rect: Rect) {
        let id = self.at.id_of(level);
        draw_view(ui, &mut painter.standing(Some(self.again())), (level, id), rect);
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
        ask_view(ui, &mut painter.standing(Some(self.again())), (level, look), width, ask)
    }
}

/// Draws a view in the whole of `rect`; one that is higher and does not scroll in itself scrolls.
fn draw_view(ui: &mut Ui, painter: &mut Painter<'_>, (level, id): (&Level, Id), rect: Rect) {
    let Some(node) = level.node() else { return };
    let (added, about, nest) = (&*level.added, level.about(), level.nest.clone());
    let is_resting = level.is_resting();
    if is_resting {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(crate::places::STANDS));
    }
    ui_widgets::within(ui, rect, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let own = OneView { added, about, node, nest, id, room: Room::Given, is_resting };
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
    d.stage.place = Size::new(width, seen(ui).y);
    d.begin(ui, node, look.1, width);
    ask(&mut d, node, look.1)
}
