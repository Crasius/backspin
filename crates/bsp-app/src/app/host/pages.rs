//! What add-ons show outside the wall and the player: their pages in the navigation, their pages in
//! the settings, their part of a game's page, the word in the window's head and the rows of the
//! quick settings.
//!
//! - **The navigation is the library's head.** A Backspin without add-on pages has none. With one,
//!   "Clips" and the pages stand as tabs after the app's mark; the search and the filter are the
//!   Clips tab's own.
//! - **The settings' sidebar has one item per page**, by the page's own title.
//! - **Pages of one group are one entry** ([`backspin_contract::group`]), as the matches of every
//!   game are in the navigation and the storages in the settings' sidebar. On top is a switch
//!   between them, in the user's order of add-ons; one alone has none and stands by its own title.
//!   The entry opens the page that was open last, across starts too, and whatever opens another one
//!   (a link, a key, a search) moves the switch with it.
//! - A page of the navigation whose add-on was switched off or taken out is gone ([`is_gone`]); the
//!   shell goes home. One of the settings says that its add-on is off ([`settings_page`]).

use std::rc::Rc;

use backspin_contract::group::Group;
use backspin_contract::limits::budget::Share;
use backspin_contract::link::{About, Condition};
use backspin_contract::place::{Content, Place};
use bsp_groups::{Own, Row};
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
use crate::app::addons::ui::move_pictures::Sources;
use crate::app::nav::Page;

/// The width a word in the head takes at most; the state line needs its own.
const STATUS_WIDTH: f32 = 160.0;
/// The room above the switch between games; a page's own padding is below it.
const SWITCH_TOP: f32 = tokens::SPACE_L;
const SWITCH: tabs::Segments = tabs::Segments::Row;

/// An entry of the navigation or of the settings' sidebar: a page, or a group of them (module doc).
#[derive(Clone, Debug)]
pub struct Tab {
    /// Where the entry leads.
    pub page: Page,
    pub title: String,
    /// Its pages, each by its words on the switch.
    pub pages: Vec<(Page, String)>,
}

impl Tab {
    pub fn has(&self, page: Page) -> bool {
        self.pages.iter().any(|(own, _)| *own == page)
    }
}

/// What the last page of the group `added` is in is kept under; none for a page of no group. A
/// group of the navigation goes by its key, one of the settings by that behind their name.
fn group_of(added: &Added) -> Option<String> {
    let first = added.contribution.group.as_ref()?.0.first()?;
    let own = if first.is_own { format!("{}/", added.addon) } else { String::new() };
    let place = if added.contribution.place == Place::Settings { "settings:" } else { "" };
    Some(format!("{place}{own}{}", first.key))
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
    all.retain(|added| host.places.stands(added, &About::None));
    all
}

/// The entries of the add-ons' pages at `place`: the navigation's, or those of the settings'
/// sidebar.
pub fn tabs(app: &mut App, place: &Place) -> Vec<Tab> {
    let all = standing(&app.host, place);
    let own = |added: &'_ Rc<Added>| (Rc::clone(added), added.contribution.group.clone());
    let all: Vec<_> = all.iter().map(own).collect();
    // The group of a page that is not the only one of its add-on there keeps its word and its switch,
    // whether another add-on is in it or not.
    let first = |group: &Option<Group>| group.as_ref()?.0.first().map(|own| own.key.clone());
    let is_single = |added: &Rc<Added>, group: &Option<Group>| {
        let is_with = |(other, its): &&(Rc<Added>, Option<Group>)| {
            other.addon == added.addon && first(its) == first(group)
        };
        group.is_none() || all.iter().filter(is_with).count() == 1
    };
    let rows = ui_view::menu::merged(all.iter().map(|(added, group)| Own {
        addon: &added.addon,
        addon_name: &added.addon_name,
        order: 0,
        group: group.as_ref(),
        can_stand_alone: is_single(added, group),
        size: Share::new(1, added.contribution.title.len()),
        levels: 0,
        what: Some(added),
    }));
    let current = app.history.current();
    rows.rest().into_iter().map(|row| tab(app, current, row)).collect()
}

fn tab(app: &mut App, current: Page, row: Row<&Rc<Added>>) -> Tab {
    let page = |app: &mut App, added: &Added| {
        let slot = app.host.slot(&added.addon, &added.contribution.id);
        let is_page = added.contribution.place == Place::Page;
        if is_page { Page::Own(slot) } else { Page::OwnSettings(slot) }
    };
    let (word, rows) = match row {
        Row::One { what, .. } => {
            let own = &what.contribution;
            let title = if own.alone.is_empty() { title(what) } else { own.alone.clone() };
            let page = page(app, what);
            return Tab { page, pages: vec![(page, title.clone())], title };
        }
        Row::Group { word, rows, .. } => (word, rows),
    };
    let mut added = Vec::new();
    for row in rows {
        row.each(&mut |own| added.push(own));
    }
    // Pages called the same go by their add-on, as the matches of each game do.
    let titles: Vec<String> = added.iter().map(|own| title(own)).collect();
    let name = |(at, own): (usize, &&Rc<Added>)| {
        let is_same = |(other, title): (usize, &String)| other != at && *title == titles[at];
        let says_nothing = titles[at] == word || titles.iter().enumerate().any(is_same);
        if says_nothing { own.addon_name.clone() } else { titles[at].clone() }
    };
    let names: Vec<String> = added.iter().enumerate().map(name).collect();
    let pages: Vec<_> = added.iter().map(|own| page(app, own)).zip(names).collect();
    let last = added.first().and_then(|own| app.ui_state.last_pages.get(&group_of(own)?));
    let last = last.cloned().and_then(|(addon, id)| {
        let own = added.iter().find(|own| own.addon == addon && own.contribution.id == id)?;
        Some(page(app, own))
    });
    let is_its = |page: &Page| pages.iter().any(|(own, _)| own == page);
    let shown = [Some(current), last].into_iter().flatten().find(is_its);
    Tab { page: shown.unwrap_or(pages[0].0), title: word, pages }
}

/// Keeps which page of a group the user is on.
pub fn keep_last(app: &mut App) {
    let (Page::Own(slot) | Page::OwnSettings(slot)) = app.history.current() else { return };
    let Some(added) = added(&app.host, slot) else { return };
    let Some(group) = group_of(&added) else { return };
    let last = &mut app.ui_state.last_pages;
    let is_it =
        |(addon, page): &(String, String)| *addon == added.addon && *page == added.contribution.id;
    if !last.get(&group).is_some_and(is_it) {
        last.insert(group, (added.addon.clone(), added.contribution.id.clone()));
    }
}

/// The title of the page of `slot`.
#[cfg(test)]
pub fn title_of(host: &Host, slot: Slot) -> String {
    added(host, slot).map_or_else(String::new, |added| title(&added))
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
        let mut painter = Painter::new(&host.places, pictures, &mut parts);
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

/// An add-on's page in `rect`, below a head, under the switch between the pages of its `tab`. The
/// one the user picked there.
pub fn body(app: &mut App, ui: &mut Ui, rect: Rect, slot: Slot, tab: Option<&Tab>) -> Option<Page> {
    let added = added(&app.host, slot)?;
    let mut picked = None;
    draw(app, ui, rect, (&added, &About::None), |ui, _| {
        if let Some(tab) = tab.filter(|tab| tab.pages.len() > 1) {
            picked = switch(ui, tab, Page::Own(slot));
        }
    });
    picked
}

/// The switch between the pages of `tab` over a page.
fn switch(ui: &mut Ui, tab: &Tab, current: Page) -> Option<Page> {
    let side = f32::from(page::PAD_SIDE);
    let height = SWITCH_TOP + tokens::HEAD_CONTROL;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let row = row.shrink2(vec2(side, 0.0)).with_min_y(row.top() + SWITCH_TOP);
    ui_widgets::within(ui, row, |ui| choose(ui, tab, current))
}

/// The pages of `tab` side by side, as a list where their names have no room; the one the user
/// picked.
fn choose(ui: &mut Ui, tab: &Tab, current: Page) -> Option<Page> {
    let names: Vec<&str> = tab.pages.iter().map(|(_, name)| name.as_str()).collect();
    let was = tab.pages.iter().position(|(page, _)| *page == current)?;
    let mut at = was;
    if tabs::segmented_width(ui, SWITCH, &names, at) <= ui.available_width() {
        tabs::segmented(ui, SWITCH, &names, &mut at);
    } else {
        dropdown::choose(ui, dropdown::Look::Header, &names, &mut at, &tab.title);
    }
    (at != was).then(|| tab.pages[at].0)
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
    let mut parts = AppParts::new(&app.library);
    let mut painter =
        Painter::new(places, &mut app.pictures, &mut parts).with_players(&mut app.players);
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

/// The head of the page of `slot` in the settings, with the switch between the pages of its `tab`:
/// the room under it, and the page the user picked.
pub fn own_head(
    ui: &mut Ui,
    content: Rect,
    (host, slot): (&Host, Slot),
    tab: Option<&Tab>,
) -> (Rect, Option<Page>) {
    let Some(tab) = tab.filter(|tab| tab.pages.len() > 1) else {
        let added = added(host, slot);
        let title = added.map_or_else(|| TITLE.get().to_owned(), |added| title(&added));
        return (settings_head(ui, content, &title), None);
    };
    let band = Rect::from_min_size(content.min, vec2(content.width(), tokens::HEADER_HEIGHT));
    let picked = panel::page_head_in(ui, band, |ui| {
        panel::head_title(ui, &tab.title);
        choose(ui, tab, Page::OwnSettings(slot))
    });
    (content.with_min_y(band.bottom()), picked)
}

/// The page of `slot` in the settings, in `below` its head and under the `card` a storage's page
/// has. Until the add-on has shown something, and when it stopped or is off, the place says so
/// in the app's words. What the user asked of the add-on and of the card.
pub fn settings_page(
    app: &mut App,
    ui: &mut Ui,
    mut below: Rect,
    (slot, card): (Slot, Option<&Card>),
) -> (Option<Asked>, Option<move_card::Asked>) {
    let added = added(&app.host, slot);
    let mut moves = None;
    if let Some(card) = card {
        let sources = Sources { library: &app.library, shelf: &mut app.pictures };
        let pictures = (&mut app.moves.pictures, sources);
        (below, moves) = move_card::show(ui, below, card, pictures);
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
        Some(Condition::Cannot(why)) => {
            let mended = addon.and_then(|own| own.rests.as_ref()?.lack.mended_by());
            let asked = Asked::Switch(added.addon.clone(), true);
            say_with(ui, below, why, mended.map(|_| (t!("others.switch_it_on"), asked)))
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
    let again = (t!("start_again"), Asked::Restart(addon.to_owned()));
    say_with(ui, rect, &t!("link.stopped", reason = why), Some(again))
}

/// [`say`] with a button under it, and what the user asks with that.
fn say_with(ui: &mut Ui, rect: Rect, words: &str, way: Option<(&str, Asked)>) -> Option<Asked> {
    say(ui, rect, words);
    let (label, asked) = way?;
    let size = vec2(160.0, tokens::ROW_CONTROL);
    let below = Rect::from_center_size(rect.center() + vec2(0.0, 40.0), size);
    let button = ui_widgets::within(ui, below, |ui| Button::secondary(label).show(ui));
    button.clicked().then_some(asked)
}

/// Words in the middle of the page's place.
fn say(ui: &Ui, rect: Rect, words: &str) {
    let (font, ink) = (TypeRole::Body.font(), theme::palette(ui.ctx()).text_secondary);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, words, font, ink);
}
