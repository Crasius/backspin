//! What add-ons show outside the wall and the player: their pages in the navigation, their pages in
//! the settings, their part of a game's page, the word in the window's head and the rows of the
//! quick settings.
//!
//! - **The navigation is the library's head.** A Backspin without add-on pages has none. With one,
//!   "Clips" and the pages stand as tabs after the app's mark; the search and the filter are the
//!   Clips tab's own.
//! - **Pages that share a name are one tab** ([`Topic::Named`]), as the matches of every game are.
//!   Its page has a switch between the games on top, in the navigation's order; one game alone has
//!   none. The tab opens the game that was open last, across starts too, and whatever opens a page
//!   of another game (a link, a key, the command search) moves the switch with it.
//! - **The settings' sidebar has one item per page**, by the page's own title.
//! - A page of the navigation whose add-on was switched off or taken out is gone ([`is_gone`]); the
//!   shell goes home. One of the settings says that its add-on is off ([`settings_page`]).

use std::rc::Rc;

use backspin_contract::link::{About, Condition};
use backspin_contract::place::{Content, Place, Topic};
use bsp_i18n::t;
use egui::{Align2, Id, Rect, Sense, Ui, UiBuilder, vec2};
use ui_settings::SettingsPage;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_view::looks;
use ui_view::{Added, NoParts, Painter, Pictures};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::{dropdown, tabs};
use ui_widgets::layout::{page, panel};

use super::manage::list::{Asked, TITLE};
use super::parts::AppParts;
use super::{Host, Slot};
use crate::app::App;
use crate::app::addons::ui::move_card::{self, Card};
use crate::app::nav::Page;

/// The width a word in the head takes at most; the state line needs its own.
const STATUS_WIDTH: f32 = 160.0;
/// The room above the switch between games; a page's own padding is below it.
const SWITCH_TOP: f32 = tokens::SPACE_L;
const SWITCH: tabs::Segments = tabs::Segments::Row;

/// A page of the navigation, or several that are one to the user (module doc).
#[derive(Clone, Debug)]
pub struct Tab {
    /// Where the tab leads.
    pub page: Page,
    pub title: String,
    /// The name its pages share.
    shared: Option<String>,
    /// Every page of it, with the add-on's name: a game's is the game's.
    pub games: Vec<(Page, String)>,
}

impl Tab {
    pub fn has(&self, page: Page) -> bool {
        self.games.iter().any(|(own, _)| *own == page)
    }
}

/// The name `added` shares with the pages that are one with it.
fn shared(added: &Added) -> Option<&str> {
    match &added.contribution.group {
        Some(Topic::Named(name)) => Some(name),
        _ => None,
    }
}

/// The page a slot stands for, while its add-on has it.
pub fn added(host: &Host, slot: Slot) -> Option<Rc<Added>> {
    named(host, host.name_of(slot))
}

/// The page `contribution` of an add-on, if it has one.
pub fn named(host: &Host, (addon, contribution): (&str, &str)) -> Option<Rc<Added>> {
    let is_it = |added: &Rc<Added>| added.addon == addon && added.contribution.id == contribution;
    let places = &host.places;
    places.at(&Place::Page, None).into_iter().chain(places.at(&Place::Settings, None)).find(is_it)
}

/// Whether the page of `slot` is there no more. Before the host has said what there is, a page
/// stands with what it showed last.
pub fn is_gone(host: &Host, slot: Slot) -> bool {
    host.places.is_known() && added(host, slot).is_none()
}

fn title(added: &Added) -> String {
    let own = &added.contribution.title;
    if own.is_empty() { added.addon_name.clone() } else { own.clone() }
}

/// The add-ons' pages at `place`. A page that has nothing to show yet says so and is left out.
fn standing(host: &Host, place: &Place) -> Vec<Rc<Added>> {
    let mut all = host.places.at(place, None);
    all.retain(|added| host.places.stands(added));
    all
}

/// The add-ons' pages in the navigation.
pub fn tabs(app: &mut App) -> Vec<Tab> {
    let mut tabs: Vec<Tab> = Vec::new();
    for added in standing(&app.host, &Place::Page) {
        let page = Page::Own(app.host.slot(&added.addon, &added.contribution.id));
        let own = (page, added.addon_name.clone());
        let shared = shared(&added);
        let with = tabs.iter_mut().find(|tab| shared.is_some() && tab.shared.as_deref() == shared);
        match with {
            Some(tab) => tab.games.push(own),
            None => tabs.push(Tab {
                page,
                title: title(&added),
                shared: shared.map(str::to_owned),
                games: vec![own],
            }),
        }
    }
    let current = app.history.current();
    for tab in &mut tabs {
        let last = tab.shared.as_ref().and_then(|name| app.ui_state.last_pages.get(name));
        let last = last.map(|(addon, page)| Page::Own(app.host.slot(addon, page)));
        if let Some(page) = [Some(current), last].into_iter().flatten().find(|page| tab.has(*page))
        {
            tab.page = page;
        }
    }
    tabs
}

/// Keeps which of the pages that are one the user is on; allocates nothing while it is the same.
pub fn keep_last(app: &mut App) {
    let Page::Own(slot) = app.history.current() else { return };
    let Some(added) = added(&app.host, slot) else { return };
    let Some(name) = shared(&added) else { return };
    let last = &mut app.ui_state.last_pages;
    let is_it =
        |(addon, page): &(String, String)| *addon == added.addon && *page == added.contribution.id;
    if !last.get(name).is_some_and(is_it) {
        last.insert(name.to_owned(), (added.addon.clone(), added.contribution.id.clone()));
    }
}

/// The title of the page of `slot`.
#[cfg(test)]
pub fn title_of(host: &Host, slot: Slot) -> String {
    added(host, slot).map_or_else(String::new, |added| title(&added))
}

/// The add-ons' pages in the settings, as items of the sidebar.
pub fn in_settings(host: &mut Host) -> Vec<(Page, String)> {
    let all = standing(host, &Place::Settings);
    let own = |added: &Rc<Added>| {
        let page = Page::OwnSettings(host.slot(&added.addon, &added.contribution.id));
        (page, title(added))
    };
    all.iter().map(own).collect()
}

/// The navigation in the library's head: "Clips" and the add-ons' pages, as tabs where `room`
/// leaves enough for `keep`, else as one list. The page the user picked.
pub fn navigation(ui: &mut Ui, pages: &[Tab], current: Page, keep: f32) -> Option<Page> {
    if pages.is_empty() {
        return None;
    }
    let mut labels = vec![t!("command.clips")];
    labels.extend(pages.iter().map(|tab| tab.title.as_str()));
    let was = pages.iter().position(|tab| tab.has(current)).map_or(0, |at| at + 1);
    let mut at = was;
    let width = tabs::tabs_width(ui, &labels);
    let row = ui.available_rect_before_wrap();
    let used = if row.width() - width >= keep {
        let size = vec2(width, tabs::TAB_HEIGHT);
        let place = Rect::from_min_size(row.left_center() - vec2(0.0, size.y / 2.0), size);
        let mut child = ui.new_child(UiBuilder::new().max_rect(place));
        tabs::tabs(&mut child, Id::unique("bsp-app navigation"), &labels, &mut at);
        place
    } else {
        let width = dropdown::header_width(ui, labels[was]);
        let size = vec2(width, tokens::HEAD_CONTROL);
        let place = Rect::from_min_size(row.left_center() - vec2(0.0, size.y / 2.0), size);
        ui_widgets::within(ui, place, |ui| {
            dropdown::choose(ui, dropdown::Look::Header, &labels, &mut at, t!("command.pages"));
        });
        place
    };
    ui.advance_cursor_after_rect(used);
    (at != was).then(|| if at == 0 { Page::Library } else { pages[at - 1].page })
}

/// The words of add-ons in the window's head, at the right end of `ui` leftwards.
pub fn status(ui: &mut Ui, host: &Host, pictures: &mut dyn Pictures) {
    for added in host.places.at(&Place::Status, None) {
        let Some(content) = host.places.show(&added, About::None) else { continue };
        let Content::View(node) = &*content else { continue };
        let mut parts = NoParts;
        let mut painter = Painter { places: &host.places, pictures, parts: &mut parts };
        let width = painter.width(ui, &added, &About::None, node);
        // Half a word says nothing: without the room for all of it, it stays away.
        if width == 0.0 || width > STATUS_WIDTH.min(ui.available_width()) {
            continue;
        }
        let size = vec2(width, tokens::HEAD_CONTROL);
        let right = ui.available_rect_before_wrap();
        let place = Rect::from_min_size(
            egui::pos2(right.right() - size.x, right.center().y - size.y / 2.0),
            size,
        );
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt((&added.addon, &added.contribution.id))
                .max_rect(place)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        painter.node(&mut child, &added, &About::None, node);
        ui.advance_cursor_after_rect(place);
    }
}

/// An add-on's page in `rect`, below a head, under the switch between the `games` that share it.
/// The page of the game the user picked there.
pub fn body(
    app: &mut App,
    ui: &mut Ui,
    rect: Rect,
    slot: Slot,
    games: &[(Page, String)],
) -> Option<Page> {
    let added = added(&app.host, slot)?;
    let mut picked = None;
    draw(app, ui, rect, (&added, &About::None), |ui, _| {
        if games.len() > 1 {
            picked = switch(ui, games, Page::Own(slot));
        }
    });
    picked
}

/// The switch between the pages of several games, as a list where their names have no room.
fn switch(ui: &mut Ui, games: &[(Page, String)], current: Page) -> Option<Page> {
    let names: Vec<&str> = games.iter().map(|(_, name)| name.as_str()).collect();
    let was = games.iter().position(|(page, _)| *page == current)?;
    let mut at = was;
    let side = f32::from(page::PAD_SIDE);
    let height = SWITCH_TOP + tokens::HEAD_CONTROL;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let row = row.shrink2(vec2(side, 0.0)).with_min_y(row.top() + SWITCH_TOP);
    ui_widgets::within(ui, row, |ui| {
        if tabs::segmented_width(ui, SWITCH, &names, at) <= row.width() {
            tabs::segmented(ui, SWITCH, &names, &mut at);
        } else {
            dropdown::choose(ui, dropdown::Look::Header, &names, &mut at, t!("command.game"));
        }
    });
    (at != was).then(|| games[at].0)
}

/// What `added` shows about `about` as a page in `rect`, under what `head` puts on its top. On a
/// page of the navigation that stands still, in the settings it scrolls away with the page.
pub fn draw(
    app: &mut App,
    ui: &mut Ui,
    rect: Rect,
    (added, about): (&Added, &About),
    head: impl FnOnce(&mut Ui, &mut SettingsPage),
) {
    let salt = (&added.addon, &added.contribution.id);
    let mut page = ui.new_child(UiBuilder::new().id_salt(salt).max_rect(rect));
    page.set_clip_rect(rect.intersect(ui.clip_rect()));
    let places = &app.host.places;
    let mut parts = AppParts::new(&app.library, &app.pictures);
    let mut painter = Painter { places, pictures: &mut app.pictures, parts: &mut parts };
    if added.contribution.place == Place::Page {
        let has_ground = places.look_of(&added.addon).is_some();
        looks::dressed(places, &mut page, &added.addon, |page| {
            if has_ground {
                page.painter().rect_filled(rect, 0, theme::palette(page.ctx()).frame);
            }
            head(page, &mut app.settings);
            painter.page(page, added, about);
        });
    } else {
        painter.page_under(&mut page, (added, about), |ui| head(ui, &mut app.settings));
    }
    let done = parts.done();
    super::parts::run(app, ui.ctx(), done);
}

/// The head of an add-on's page in the settings; the room under it.
pub fn settings_head(ui: &mut Ui, content: Rect, title: &str) -> Rect {
    let band = Rect::from_min_size(content.min, vec2(content.width(), tokens::HEADER_HEIGHT));
    panel::page_head_in(ui, band, |ui| panel::head_title(ui, title));
    content.with_min_y(band.bottom())
}

/// The page of `slot` in the settings, in `content` under its head and under the `card` a storage's
/// page has. Until the add-on has shown something, and when it stopped or is off, the place says so
/// in the app's words. What the user asked of the add-on and of the card.
pub fn settings_page(
    app: &mut App,
    ui: &mut Ui,
    content: Rect,
    (slot, card): (Slot, Option<&Card>),
) -> (Option<Asked>, Option<move_card::Asked>) {
    let added = added(&app.host, slot);
    let title = added.as_ref().map_or_else(|| TITLE.get().to_owned(), |added| title(added));
    let mut below = settings_head(ui, content, &title);
    let mut moves = None;
    if let Some(card) = card {
        (below, moves) = move_card::show(ui, below, card);
    }
    let Some(added) = added else {
        say(ui, below, t!("addons.page_off"));
        return (None, moves);
    };
    let addons = app.host.places.addons();
    let addon = addons.iter().find(|own| own.package.id == added.addon);
    let shows = app.host.places.show(&added, About::None).is_some();
    let asked = match addon.map(|own| &own.condition) {
        // Nothing answers what the user would do in the view it showed last.
        Some(Condition::Paused(why) | Condition::Stopped(why)) => {
            stopped(ui, below, (&added.addon, why))
        }
        _ if !shows => {
            say(ui, below, t!("addons.page_starting"));
            None
        }
        _ => {
            draw(app, ui, below, (&added, &About::None), |_, _| {});
            None
        }
    };
    (asked, moves)
}

/// Why the add-on shows nothing, with the way to start it again under it.
fn stopped(ui: &mut Ui, rect: Rect, (addon, why): (&str, &str)) -> Option<Asked> {
    say(ui, rect, &t!("link.stopped", reason = why));
    let size = vec2(160.0, tokens::ROW_CONTROL);
    let below = Rect::from_center_size(rect.center() + vec2(0.0, 40.0), size);
    let again = ui_widgets::within(ui, below, |ui| Button::secondary(t!("start_again")).show(ui));
    again.clicked().then(|| Asked::Restart(addon.to_owned()))
}

/// Words in the middle of the page's place.
fn say(ui: &Ui, rect: Rect, words: &str) {
    let (font, ink) = (TypeRole::Body.font(), theme::palette(ui.ctx()).text_secondary);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, words, font, ink);
}
