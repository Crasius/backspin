//! What add-ons show outside the wall and the player: their pages in the navigation, their pages in
//! the settings, their part of a game's page, the word in the window's head and the rows of the
//! quick settings.
//!
//! - **The navigation is the library's head.** A Backspin without add-on pages has none. With one,
//!   "Clips" and the pages stand as tabs after the app's mark; the search and the filter are the
//!   Clips tab's own.
//! - **The settings' sidebar names whose page it is**, as "Uploads" among Backspin's own pages says
//!   nobody's: the add-on's name, and the page's after it only where an add-on has several. The page
//!   itself has its own title.
//! - A page whose add-on was switched off or taken out is gone ([`is_gone`]); the shell goes home.

use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::place::{Content, Place};
use bsp_i18n::t;
use egui::{Id, Rect, Ui, UiBuilder, vec2};
use ui_theme::theme::{self, tokens};
use ui_view::looks;
use ui_view::{Added, NoParts, Painter, Pictures};
use ui_widgets::controls::{dropdown, tabs};
use ui_widgets::layout::panel;

use super::parts::AppParts;
use super::{Host, Slot};
use crate::app::App;
use crate::app::nav::Page;

/// The width a word in the head takes at most; the state line needs its own.
const STATUS_WIDTH: f32 = 160.0;

/// An add-on's page as a tab or an item of the settings' sidebar.
#[derive(Clone, Debug)]
pub struct Tab {
    pub page: Page,
    pub title: String,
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

/// The add-ons' pages in the navigation, or those in the settings. A page that has nothing to
/// show yet says so and is left out.
pub fn tabs(host: &mut Host, place: &Place) -> Vec<Tab> {
    let mut all = host.places.at(place, None);
    all.retain(|added| host.places.stands(added));
    all.iter()
        .map(|added| {
            let slot = host.slot(&added.addon, &added.contribution.id);
            let page =
                if *place == Place::Page { Page::Own(slot) } else { Page::OwnSettings(slot) };
            let has_one = all.iter().filter(|other| other.addon == added.addon).count() == 1;
            let title = match title(added) {
                title if *place != Place::Settings || title == added.addon_name => title,
                _ if has_one => added.addon_name.clone(),
                title => format!("{}: {title}", added.addon_name),
            };
            Tab { page, title }
        })
        .collect()
}

/// The navigation in the library's head: "Clips" and the add-ons' pages, as tabs where `room`
/// leaves enough for `keep`, else as one list. The page the user picked.
pub fn navigation(ui: &mut Ui, pages: &[Tab], current: Page, keep: f32) -> Option<Page> {
    if pages.is_empty() {
        return None;
    }
    let mut labels = vec![t!("command.clips")];
    labels.extend(pages.iter().map(|tab| tab.title.as_str()));
    let was = pages.iter().position(|tab| tab.page == current).map_or(0, |at| at + 1);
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

/// An add-on's page in `rect`, below a head.
pub fn body(app: &mut App, ui: &mut Ui, rect: Rect, slot: Slot) {
    let Some(added) = added(&app.host, slot) else { return };
    draw(app, ui, rect, &added, &About::None);
}

/// What `added` shows about `about` as a page in `rect`.
pub fn draw(app: &mut App, ui: &mut Ui, rect: Rect, added: &Added, about: &About) {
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
            painter.page(page, added, about);
        });
    } else {
        painter.page(&mut page, added, about);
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

/// The title of the page of `slot`.
pub fn title_of(host: &Host, slot: Slot) -> String {
    added(host, slot).map_or_else(String::new, |added| title(&added))
}
