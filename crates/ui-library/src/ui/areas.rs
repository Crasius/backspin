//! The library as areas add-ons stand in (`ui_view::areas`): the whole of it, and in it the list at
//! its left, the row of the filters, the wall of clips or what is said while there is none, and the
//! clip's details; in the window's head the bar of a selection.
//!
//! - **Untouched, it is drawn as it always was**: the areas somebody stands in are looked up once a
//!   frame, and every other one is drawn at once.
//! - **What frames an area stays the app's**: the title and Hide over the list, the title, the star
//!   and the cross over the details with the way to the clips before and after under them, the head
//!   over the clips of an add-on's line. So there is always a way back.
//! - **What the app draws reaches the edge** of its panel, and scrolls there. What stands with it
//!   keeps the room the app's own words have there ([`room`]).
//! - **While there is no clip** the wall gives way to what says so and has the ways out: whoever has
//!   the wall their own way needs nothing for that.
//! - **The add-ons are told what the wall shows** before one of them is asked about it, in every
//!   frame in which somebody stands here.
//! - **What is not drawn any more is closed at once** ([`Drawn`]): the details with their panel, the
//!   bar with the selection, all of it as the user leaves the page ([`left`]).
//! - **How wide** the list and the details stand beside the wall is the user's ([`widths`]).

pub(super) mod widths;

use std::rc::Rc;

use backspin_contract::link::About;
use egui::epaint::MarginF32;
use egui::{Pos2, Rect, Ui, pos2, vec2};
use ui_theme::theme::tokens;
use ui_view::areas::{self, Held, SeenIn, Spot, Stood, Subject, Surface, Walk};
use ui_view::{Added, Painter, Places};

use super::added::views::{self, Wall};
use super::added::{rail, scope, tools};
use super::card::answer;
use super::{PAGE_PADDING, Page, View, details, filters, grid, select};
use crate::logic::filter::Filter;

pub(super) const LIBRARY: &str = "backspin/library";
pub(super) const RAIL: &str = "backspin/library/rail";
pub(super) const FILTERS: &str = "backspin/library/filters";
pub(super) const CLIPS: &str = "backspin/library/clips";
pub(super) const EMPTY: &str = "backspin/library/empty";
pub(super) const DETAILS: &str = "backspin/library/details";
const SELECTION: &str = "backspin/library/selection";

/// How high the wall, the list and the details, and what is said without a clip stand among other
/// parts of a view (our own).
const WALL_HEIGHT: f32 = 480.0;
const SIDE_HEIGHT: f32 = 360.0;
const EMPTY_HEIGHT: f32 = 240.0;

/// What the page and the view of a frame lend.
type Parts<'s, 'p, 'v> = (&'s mut Page<'p>, &'s mut View<'v>);

/// The areas with somebody in them, as they were drawn in the last frame and in this one.
#[derive(Default)]
pub(crate) struct Drawn {
    last: Vec<&'static str>,
    now: Vec<&'static str>,
    /// What the add-ons were told of the wall last: its order and its clips by their revisions, and
    /// its filter.
    told: Option<((u64, u64), Filter)>,
    /// Whoever has the page their own way put the details somewhere in this frame.
    has_details: bool,
    /// Where the page itself puts them in this frame, without their [`room`] and with it.
    placed: Vec<(&'static str, Rect, Rect)>,
}

/// The frame begins: the add-ons hear what the wall shows, the page knows whether the list has a
/// place, and what the user pressed the keys of a view in `full` for is done.
pub(super) fn begin(ui: &Ui, (page, view): Parts<'_, '_, '_>, full: Rect) {
    let state = &mut page.state.added;
    (state.is_rail_taken, state.is_replaced) = (false, false);
    if page.taken.is_free() {
        return;
    }
    tell(page);
    let rail = page.state.widths.rail_in(full.width(), page.state.details.is_open());
    let rail = stood(ui, (page, view), RAIL, rail - room(RAIL).sum().x);
    page.state.added.is_rail_taken = rail.is_any();
    let library = stood(ui, (page, view), LIBRARY, full.width());
    page.state.added.is_replaced = library.is_replaced;
    if hears_keys(ui, page) {
        lent((page, view), LIBRARY, |own, painter, spot| {
            areas::keys(ui, painter, own, spot, full.width());
        });
    }
}

/// Says what the wall shows, once for each change of it: that has all its clips.
fn tell(page: &mut Page<'_>) {
    let Some(places) = page.places else { return };
    let of = (page.derived.arranged(), page.model.version());
    let is_same = |(last, filter): &((u64, u64), Filter)| *last == of && filter == page.filter;
    if !page.state.areas.told.as_ref().is_some_and(is_same) {
        places.wall_shows(tools::wall(page));
        page.state.areas.told = Some((of, page.filter.clone()));
    }
}

/// Not while a question, a menu or what an add-on opened takes them first.
fn hears_keys(ui: &Ui, page: &Page<'_>) -> bool {
    let is_busy = page.is_covered || page.state.confirming.is_some() || page.state.grid.has_menu;
    ui.is_enabled() && !is_busy
}

/// The frame is over: what is not drawn any more is closed.
pub(super) fn end(page: &mut Page<'_>) {
    let Drawn { last, now, has_details, placed, .. } = &mut page.state.areas;
    placed.clear();
    page.state.details.set_placed(std::mem::take(has_details));
    if let Some(places) = page.places {
        for area in last.iter().filter(|area| !now.contains(area)) {
            places.left_area(area);
        }
    }
    std::mem::swap(last, now);
    now.clear();
}

/// The user left the page.
pub(crate) fn left(drawn: &mut Drawn, places: &Places) {
    if !drawn.last.is_empty() || !drawn.now.is_empty() {
        *drawn = Drawn::default();
        places.left_area(LIBRARY);
    }
}

/// Whether what add-ons have in `area` by a place of their own stands among the others there.
pub(super) fn has_moved(page: &Page<'_>, area: &str) -> bool {
    let has_moved = |places: &Places| {
        let (about, game) = subject(page, area);
        places.has_moved(area, game.as_deref(), &about)
    };
    page.places.filter(|_| !page.taken.is_free()).is_some_and(has_moved)
}

/// Whether somebody stands in `area`.
pub(super) fn is_taken(page: &Page<'_>, area: &str) -> bool {
    !page.taken.is_free() && page.taken.has(area, game_of(page, area))
}

/// The room between an area and the edges of where it stands on the page.
fn room(area: &str) -> MarginF32 {
    let sides = |side| MarginF32::symmetric(side, 0.0);
    match area {
        RAIL => MarginF32 { bottom: rail::SIDE, ..sides(rail::SIDE) },
        CLIPS => MarginF32 { top: tokens::SPACE_S, bottom: PAGE_PADDING, ..sides(PAGE_PADDING) },
        EMPTY => MarginF32 { bottom: PAGE_PADDING, ..MarginF32::ZERO },
        _ => MarginF32::ZERO,
    }
}

/// Draws `area` with everybody who stands in it into `rect`, where it reaches the edges.
pub(super) fn show(ui: &mut Ui, (page, view): Parts<'_, '_, '_>, area: &'static str, rect: Rect) {
    if !is_taken(page, area) {
        return areas::scoped(ui, area, rect, |ui| draw(ui, (page, view), area, rect));
    }
    let placed = rect - room(area);
    page.state.areas.now.push(area);
    page.state.areas.placed.push((area, placed, rect));
    lent((page, view), area, |own, painter, spot| areas::show(ui, painter, own, spot, placed));
}

/// How high `area` is with everybody who stands in it.
pub(super) fn high(ui: &Ui, parts: Parts<'_, '_, '_>, area: &str, width: f32) -> f32 {
    let high = lent(parts, area, |own, painter, spot| areas::high(ui, painter, own, spot, width));
    high.unwrap_or_default()
}

/// Who has `area` their own way in this frame, where it reaches the edges of `width`.
pub(super) fn instead(
    ui: &Ui,
    (page, view): Parts<'_, '_, '_>,
    area: &str,
    width: f32,
) -> Option<Rc<Added>> {
    if !is_taken(page, area) {
        return None;
    }
    let width = width - room(area).sum().x;
    let own = lent((page, view), area, |own, painter, spot| {
        areas::instead(ui, painter, own, spot, width)
    });
    own.flatten()
}

/// Who stands in `area` in this frame.
fn stood(ui: &Ui, (page, view): Parts<'_, '_, '_>, area: &str, width: f32) -> Stood {
    if !is_taken(page, area) {
        return Stood::default();
    }
    let stood = lent((page, view), area, |own, painter, spot| {
        areas::resolve(ui, painter, own, spot, width)
    });
    stood.unwrap_or_default()
}

/// The bar of the selection in the head's `row`, with everybody who stands in it.
pub(super) fn bar(ui: &mut Ui, row: Rect, page: &mut Page<'_>, painter: Option<Painter<'_>>) {
    let picked = answer::picked(page);
    let Some(mut painter) = painter.filter(|_| page.taken.has(SELECTION, picked.game())) else {
        return areas::scoped(ui, SELECTION, row, |ui| select::bar(ui, row, page));
    };
    let about = picked.about();
    page.state.areas.now.push(SELECTION);
    let hears_keys = hears_keys(ui, page);
    let spot = Spot { area: SELECTION, about: &about, game: picked.game() };
    let own = &mut Bar(page);
    if hears_keys {
        areas::keys(ui, &mut painter, own, spot, row.width());
    }
    areas::show(ui, &mut painter, own, spot, row);
}

/// What `area` is about, and that one's game.
fn subject(page: &Page<'_>, area: &str) -> Subject {
    let about = match area {
        EMPTY => About::None,
        DETAILS => details::current(page).map_or_default(details::about),
        _ => About::Wall,
    };
    (about, game_of(page, area).map(str::to_owned))
}

fn game_of<'a>(page: &'a Page<'_>, area: &str) -> Option<&'a str> {
    let game = match area {
        DETAILS => details::current(page).map(|entry| &entry.sidecar.game),
        _ => page.filter.game.as_ref(),
    };
    game.map(bsp_model::game::GameId::as_str)
}

/// Does `then` with the app's own way of drawing and the page's painter, which it has back
/// afterwards; then what a view asked of the wall is done. `None` while the app has no add-ons.
fn lent<R>(
    (page, view): Parts<'_, '_, '_>,
    area: &str,
    then: impl FnOnce(&mut Own<'_, '_, '_>, &mut Painter<'_>, Spot<'_>) -> R,
) -> Option<R> {
    let mut painter = view.painter.take()?;
    let (about, game) = subject(page, area);
    let spot = Spot { area, about: &about, game: game.as_deref() };
    let mut wall = Wall::of(page);
    let mut with_wall = painter.borrowed();
    with_wall.parts = &mut wall;
    let done = then(&mut Own { page, view }, &mut with_wall, spot);
    view.painter = Some(painter);
    if wall.settle(page) {
        page.derive();
    }
    Some(done)
}

/// Draws the app's own `area` into `rect`.
fn draw(ui: &mut Ui, (page, view): Parts<'_, '_, '_>, area: &str, rect: Rect) {
    match area {
        LIBRARY => library(ui, (page, view), rect),
        RAIL => {
            rail::lines(ui, rect, page, view);
            if page.state.added.is_replaced {
                page.derive();
            }
        }
        CLIPS => ui_widgets::within(ui, rect, |ui| grid::show(ui, page, view)),
        FILTERS => filters::row(ui, rect, page),
        EMPTY => ui_widgets::within(ui, rect, |ui| grid::say(ui, page, view)),
        DETAILS => {
            page.state.areas.has_details = page.state.added.is_replaced;
            details::blocks(ui, rect, page, view);
        }
        // Not one of the library's: nothing.
        _ => {}
    }
}

/// `rect`, the app's own part of `area`, up to the edge on each side where nothing stands between
/// them. Where an add-on puts the area somewhere there is no edge.
fn to_the_edges(drawn: &Drawn, area: &str, rect: Rect) -> Rect {
    let of_it =
        |(own, placed, edge): &(&str, Rect, Rect)| (*own == area).then_some((*placed, *edge));
    let Some((placed, edge)) = drawn.placed.iter().find_map(of_it) else { return rect };
    let to = |own: f32, placed: f32, edge: f32| if (own - placed).abs() < 0.5 { edge } else { own };
    Rect::from_min_max(
        pos2(to(rect.left(), placed.left(), edge.left()), to(rect.top(), placed.top(), edge.top())),
        pos2(
            to(rect.right(), placed.right(), edge.right()),
            to(rect.bottom(), placed.bottom(), edge.bottom()),
        ),
    )
}

/// The page as Backspin has it: the list, the wall under its rows, the details.
fn library(ui: &mut Ui, (page, view): Parts<'_, '_, '_>, full: Rect) {
    let columns = widths::columns(full, page);
    if let Some(rail) = columns.rail {
        rail::show(ui, rail, page, view);
        // What was picked there is asked for, or stands on the wall, in this frame.
        page.derive();
    }
    let wall = scope::head(ui, columns.wall, page, view);
    let wall = filters::chips(ui, wall, page, view);
    if grid::has_clips(page) {
        show(ui, (page, view), CLIPS, wall);
    } else {
        areas::scoped(ui, CLIPS, wall, |ui| draw(ui, (page, view), CLIPS, wall));
    }
    if let Some(panel) = columns.details {
        details::show(ui, panel, page, view);
    }
    widths::lines(ui, full, &columns, page);
}

/// The areas in the library, each as wide as it is where that is `width` wide.
fn parts(page: &Page<'_>, width: f32) -> Vec<(&'static str, f32)> {
    let whole = Rect::from_min_size(Pos2::ZERO, vec2(width, 0.0));
    let widths::Columns { rail, wall, details: panel } = widths::columns(whole, page);
    let inner = wall.width() - 2.0 * PAGE_PADDING;
    let clips = if grid::has_clips(page) { CLIPS } else { EMPTY };
    let rail = rail.map(|rail| (RAIL, rail.width() - room(RAIL).sum().x));
    let panel = panel.map(|panel| (DETAILS, details::inner(panel).width()));
    rail.into_iter().chain([(FILTERS, inner), (clips, inner)]).chain(panel).collect()
}

/// The app's own way of drawing the library's areas.
struct Own<'s, 'p, 'v> {
    page: &'s mut Page<'p>,
    view: &'s mut View<'v>,
}

impl Surface for Own<'_, '_, '_> {
    fn high(&mut self, ui: &Ui, painter: &mut Painter<'_>, area: &str, width: f32) -> f32 {
        match area {
            FILTERS => filters::high(ui, self.page, width),
            RAIL if !self.fills(ui, painter, RAIL) => 0.0,
            RAIL | DETAILS => SIDE_HEIGHT,
            EMPTY => EMPTY_HEIGHT,
            _ => WALL_HEIGHT,
        }
    }

    fn draw(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, area: &str, rect: Rect) {
        let rect = to_the_edges(&self.page.state.areas, area, rect);
        let mut view = self.view.lent(painter);
        draw(ui, (self.page, &mut view), area, rect);
        self.view.actions = std::mem::take(&mut view.actions);
    }

    fn walk(
        &mut self,
        ui: &Ui,
        painter: &mut Painter<'_>,
        (area, width): (&str, f32),
        walk: &mut Walk<'_>,
    ) {
        if area != LIBRARY {
            return;
        }
        for (part, width) in parts(self.page, width) {
            let (about, game) = subject(self.page, part);
            let spot = Spot { area: part, about: &about, game: game.as_deref() };
            walk.area(ui, painter, self, spot, width);
        }
    }

    /// Without a line the list has nothing of its own.
    fn fills(&mut self, _: &Ui, _: &mut Painter<'_>, area: &str) -> bool {
        match area {
            RAIL => !self.page.state.added.lists.read.is_empty(),
            _ => backspin_contract::area::named(area).is_some_and(|own| own.fills),
        }
    }

    fn about(&self, area: &str) -> Option<Subject> {
        matches!(area, EMPTY | DETAILS).then(|| subject(self.page, area))
    }

    fn held(&self, area: &str) -> Vec<Held> {
        let all: Vec<(Rc<Added>, About)> = match area {
            LIBRARY => scope::shown_head(self.page).into_iter().collect(),
            CLIPS => {
                views::heads(self.page).into_iter().map(|(own, about, _)| (own, about)).collect()
            }
            RAIL => {
                let all = self.page.state.added.lists.read.iter();
                let all = all.filter(|own| own.node().is_some());
                all.map(|own| (Rc::clone(&own.added), About::None)).collect()
            }
            DETAILS => details::held(self.page),
            _ => Vec::new(),
        };
        let held = |(added, about)| Held { added, about, seen_in: SeenIn::Itself };
        all.into_iter().map(held).collect()
    }
}

/// The app's own bar of a selection.
struct Bar<'s, 'p>(&'s mut Page<'p>);

impl Surface for Bar<'_, '_> {
    fn high(&mut self, _: &Ui, _: &mut Painter<'_>, _: &str, _: f32) -> f32 {
        tokens::HEAD_CONTROL
    }

    fn draw(&mut self, ui: &mut Ui, _: &mut Painter<'_>, _: &str, rect: Rect) {
        select::bar(ui, rect, self.0);
    }
}
