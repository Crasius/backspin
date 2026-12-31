//! A settings page as an area add-ons stand in (`ui_view::areas`): all that is under its head. A
//! game's page is one; the gallery of the games, what the search finds and the overlay editor are
//! none.
//!
//! - **Untouched, it is drawn as it always was**: one look into a map says that nobody stands there.
//! - **Else it is laid out by how high it is**, which nobody knows before it is drawn: what it was
//!   the time before counts, and a pass in which it is another is drawn again.
//! - **A page an add-on has in the place of a game's** has the way back over it, and the tabs only
//!   where it shows Backspin's page too: they are of that one. What another add-on has there as a
//!   tab is behind its "More".
//! - **A tab of an add-on** (`Place::GameSettings`) is that add-on's own page: who stands around or
//!   beside the page stands at Backspin's tabs.
//! - **When the user leaves the page** all that add-ons had in it is closed at once ([`left`]).

use std::cell::Cell;
use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::place::Place;
use egui::{Rect, Sense, Ui, Vec2, vec2};
use ui_view::areas::{self, Held, SeenIn, Spot, Surface, Walk};
use ui_view::{Added, Painter, Places};

use super::{PAD_SIDE, export, game, lines, table};
use crate::page::{Page, SettingsPage};
use crate::ui::{about, bind};

const GAMES: &str = "backspin/settings/games";

/// The page that shows, as an area.
pub(super) struct Here {
    which: Page,
    about: About,
    /// Whether anybody stands in it.
    is_taken: bool,
    /// Whether Backspin's own page is there: an add-on's page can leave it out.
    pub has_own: bool,
}

const fn area_of(page: Page) -> &'static str {
    match page {
        Page::Recording => "backspin/settings/recording",
        Page::Audio => "backspin/settings/audio",
        Page::Keys => "backspin/settings/keys",
        Page::Games => GAMES,
        Page::Storage => "backspin/settings/storage",
        Page::Export => "backspin/settings/export",
        Page::General => "backspin/settings/general",
        Page::About => "backspin/settings/about",
    }
}

impl Here {
    /// The area `which` is with this `query` in the search, on a page so wide. What add-ons had in
    /// the one before is closed, and what the user pressed one of their keys for is done.
    pub fn of(
        ui: &Ui,
        page: &mut SettingsPage,
        (which, query): (Page, &str),
        painter: &mut Painter<'_>,
        width: f32,
        now: f64,
    ) -> Option<Self> {
        // A game that left the gallery (its entry went, it stopped) has no page.
        page.view.game.take_if(|game| page.texts.tile(game).is_none());
        let about = match (which, &page.view.game) {
            _ if table::normalized(query).is_some() => None,
            (Page::Games, game) => game.as_ref().map(|game| About::Game(game.as_str().to_owned())),
            _ => Some(About::None),
        };
        let area = about.as_ref().map(|_| area_of(which));
        if page.view.area != area {
            left(page, painter.places);
            page.view.area = area;
        }
        let mut here = Self { which, about: about?, is_taken: false, has_own: true };
        let area = area?;
        here.is_taken = painter.places.taken(area).has(area, here.game());
        if here.is_taken {
            let own = &mut here.own(page, painter, now);
            let width = width - 2.0 * f32::from(PAD_SIDE);
            areas::keys(ui, painter, own, here.spot(), width);
            here.has_own = own.is_met.get();
        }
        Some(here)
    }

    /// The game whose page it is.
    fn game(&self) -> Option<&str> {
        if let About::Game(game) = &self.about { Some(game) } else { None }
    }

    const fn area(&self) -> &'static str {
        area_of(self.which)
    }

    fn spot(&self) -> Spot<'_> {
        Spot { area: self.area(), about: &self.about, game: self.game() }
    }

    /// Draws it at the cursor of `ui`, which scrolls, with everybody who stands in it.
    pub fn show(&self, ui: &mut Ui, page: &mut SettingsPage, painter: &mut Painter<'_>, now: f64) {
        if !self.is_taken {
            let used = areas::scoped_as_drawn(ui, self.area(), |ui| own(ui, page, self.which, now));
            ui.advance_cursor_after_rect(used);
            return;
        }
        let own = &mut self.own(page, painter, now);
        let (spot, width) = (self.spot(), ui.available_width());
        let high = areas::high(ui, painter, own, spot, width);
        let (rect, _) = ui.allocate_exact_size(vec2(width, high), Sense::hover());
        areas::show(ui, painter, own, spot, rect);
    }

    /// Backspin's own page for the areas.
    fn own<'p>(&'p self, page: &'p mut SettingsPage, painter: &Painter<'_>, now: f64) -> Own<'p> {
        let is_game = self.which == Page::Games;
        let tabs = is_game.then(|| painter.places.at(&Place::GameSettings, self.game()));
        let tabs = tabs.unwrap_or_default();
        Own { page, here: self, tabs, is_met: Cell::new(false), now }
    }
}

/// The user is on another page: what add-ons had in the one before is closed.
pub(crate) fn left(page: &mut SettingsPage, places: &Places) {
    if let Some(area) = page.view.area.take() {
        places.left_area(area);
    }
}

/// Draws Backspin's own page from the top of `ui`; the room it took.
fn own(ui: &mut Ui, page: &mut SettingsPage, which: Page, now: f64) -> Rect {
    match (which, page.view.game.clone()) {
        (Page::Games, Some(game)) => game::show(ui, page, &game, now),
        (Page::Export, _) => export::show(ui, page, now),
        (Page::About, _) => about::show(ui, page, now),
        _ => {
            lines(ui, page, which, now);
            if which == Page::Keys {
                bind::addon_keys::show(ui, page);
            }
        }
    }
    ui.min_rect()
}

/// Backspin's own page for the areas.
struct Own<'p> {
    page: &'p mut SettingsPage,
    here: &'p Here,
    /// What add-ons have on a game's page as tabs.
    tabs: Vec<Rc<Added>>,
    /// Whether a walk through all that is there came to it.
    is_met: Cell<bool>,
    now: f64,
}

impl Surface for Own<'_> {
    fn high(&mut self, ui: &Ui, _: &mut Painter<'_>, _: &str, _: f32) -> f32 {
        let known = self.page.view.high.filter(|(page, _)| *page == self.here.which);
        known.map_or_else(|| ui.clip_rect().height(), |(_, high)| high)
    }

    fn draw(&mut self, ui: &mut Ui, _: &mut Painter<'_>, _: &str, rect: Rect) {
        let used = ui_widgets::within(ui, rect, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            own(ui, self.page, self.here.which, self.now)
        });
        let high = Some((self.here.which, used.height()));
        if self.page.view.high != high {
            self.page.view.high = high;
            ui.ctx().request_discard("a settings page is as high as it is drawn");
            // The pass that knows it may be the last one of this frame.
            ui.ctx().request_repaint();
        }
    }

    fn walk(&mut self, _: &Ui, _: &mut Painter<'_>, _: (&str, f32), _: &mut Walk<'_>) {
        self.is_met.set(true);
    }

    fn held(&self, _: &str) -> Vec<Held> {
        let held = |added: &Rc<Added>| {
            let (added, about) = (Rc::clone(added), self.here.about.clone());
            Held { added, about, seen_in: SeenIn::Itself }
        };
        self.tabs.iter().map(held).collect()
    }
}
