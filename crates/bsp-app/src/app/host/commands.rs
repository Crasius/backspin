//! The command search (Ctrl+K): everything the app and its add-ons can open or do, found by typing.
//!
//! - It opens only while an add-on that did not come with Backspin brings an action or a page:
//!   without one everything has its place in the window, and Ctrl+K does nothing.
//! - It stands near the window's top at one size, so nothing jumps while the list gets shorter. The
//!   first entry is always chosen: typing and Enter is enough.
//! - The add-ons' own actions come first, then the pages. An entry of an add-on names it at its
//!   right end, before its key.
//! - **An action's key** ([`Contribution::key`]) runs it from every page, and a page's key opens
//!   it. The app's own keys are read before, so an add-on takes none of them away, but a key with
//!   two of Ctrl, Shift and Alt is asked first ([`first_keys`]): the wall's Ctrl+A would take
//!   Ctrl+Shift+A too. While something is typed, or a question stands, only the search field and
//!   the question have the keys.
//!
//! [`Contribution::key`]: backspin_contract::place::Contribution::key

use std::rc::Rc;

use backspin_contract::link::{About, AddonState};
use backspin_contract::place::Place;
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{
    Align2, Context, EventFilter, Id, Key, KeyboardShortcut, Modal, Modifiers, Rect, ScrollArea,
    Sense, Ui, WidgetInfo, pos2, vec2,
};
use ui_theme::keys::{consume_shortcut, is_typing};
use ui_theme::surfaces;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons, style};
use ui_view::{Added, KeyTurn};
use ui_widgets::controls::field::{self, SearchLook};
use ui_widgets::layout::row;
use ui_widgets::{elide, glyph};

use super::contract_id;
use crate::app::nav::{Move, Page, Section};
use crate::app::{App, actions};

const OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::K);
/// How many entries stand without scrolling.
const ROWS: f32 = 9.0;
const ROW: f32 = tokens::LIST_ROW;
const WIDTH: f32 = 560.0;
const PAD: f32 = tokens::SPACE_S;
/// From the window's top.
const TOP: f32 = 96.0;

#[derive(Default)]
pub struct Commands {
    open: Option<Search>,
}

#[cfg(test)]
impl Commands {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }
}

#[derive(Default)]
struct Search {
    query: String,
    at: usize,
    /// Drawn before: the field has the focus.
    stood: bool,
}

/// What an entry does.
#[derive(Clone)]
enum Does {
    Open(Page),
    Run(Rc<Added>),
}

struct Entry {
    label: String,
    icon: icons::Icon,
    /// Whose it is, for an add-on's.
    whose: String,
    key: String,
    does: Does,
}

/// At the end of a frame, after the pages read their keys: opens the search, draws it, and runs an
/// add-on's action by its key.
pub fn show(app: &mut App, ctx: &Context) {
    let is_asked = app.host.asks.is_open() || app.host.uninstalls.is_asking();
    if is_offered(app) && ctx.input_mut(|input| consume_shortcut(input, OPEN)) && !is_asked {
        app.host.commands.open = match app.host.commands.open.take() {
            Some(_) => None,
            None => Some(Search::default()),
        };
        ctx.request_repaint();
        return;
    }
    if let Some(mut search) = app.host.commands.open.take() {
        match draw(app, ctx, &mut search) {
            Outcome::Stands => app.host.commands.open = Some(search),
            Outcome::Closed => ctx.request_repaint(),
            Outcome::Picked(does) => {
                run(app, ctx, does);
                ctx.request_repaint();
            }
        }
        return;
    }
    if !is_asked && !ctx.egui_wants_keyboard_input() {
        by_key(app, ctx, KeyTurn::Last);
    }
}

/// At the start of a frame, before Backspin reads its own keys: the add-ons' keys that one of those
/// would take as well.
pub fn first_keys(app: &mut App, ctx: &Context) {
    let is_asked = app.host.asks.is_open() || app.host.uninstalls.is_asking();
    let is_modal = ctx.memory(|memory| memory.top_modal_layer().is_some());
    if !is_asked && !is_modal && !is_typing(ctx) && !surfaces::capture_listens(ctx) {
        by_key(app, ctx, KeyTurn::First);
    }
}

/// Runs the action or opens the page of an add-on whose key was pressed, of those `asked` now.
fn by_key(app: &mut App, ctx: &Context, asked: KeyTurn) {
    let is_pressed = |added: &Rc<Added>| {
        let key = added.contribution.key.as_deref().and_then(ui_view::shortcut);
        key.filter(|key| KeyTurn::of(*key) == asked)
            .is_some_and(|key| ctx.input_mut(|input| consume_shortcut(input, key)))
    };
    let action = app.host.places.at(&Place::Command, None).into_iter().find(is_pressed);
    let does = action.map(Does::Run).or_else(|| {
        let mut pages = app.host.places.at(&Place::Page, None);
        pages.retain(|added| {
            added.contribution.key.is_some() && app.host.places.stands(added, &About::None)
        });
        let page = pages.into_iter().find(is_pressed)?;
        Some(Does::Open(Page::Own(app.host.slot(&page.addon, &page.contribution.id))))
    });
    if let Some(does) = does {
        run(app, ctx, does);
    }
}

/// Whether an add-on from elsewhere that is on brings something to find (module doc).
fn is_offered(app: &App) -> bool {
    let addons = app.host.places.addons();
    let brings = |own: &AddonState| {
        let mut pieces = own.package.setup.contributions.iter();
        pieces.any(|piece| matches!(piece.place, Place::Command | Place::Page))
    };
    addons.iter().any(|own| own.is_on && !own.is_ours && brings(own))
}

fn run(app: &mut App, ctx: &Context, does: Does) {
    match does {
        Does::Open(page) => {
            app.settings_query.clear();
            actions::navigate(app, ctx, Move::Open(page));
        }
        Does::Run(added) => {
            let open = app.stage.editor().clip().filter(|_| app.stage.is_open());
            let about = open.map_or(About::None, |entry| About::Clip(contract_id(entry.id)));
            app.host.places.run(&added, about);
        }
    }
}

/// Every entry, the add-ons' actions first.
fn entries(app: &mut App) -> Vec<Entry> {
    let mut entries = Vec::new();
    for added in app.host.places.at(&Place::Command, None) {
        let own = &added.contribution;
        entries.push(Entry {
            label: if own.title.is_empty() { added.addon_name.clone() } else { own.title.clone() },
            icon: super::own_icon(&added).unwrap_or(icons::LIGHTNING),
            whose: added.addon_name.clone(),
            key: own.key.clone().unwrap_or_default(),
            does: Does::Run(added),
        });
    }
    let mut page = |label: &str, icon, whose: &str, key: Option<&String>, page| {
        let (label, whose) = (label.to_owned(), whose.to_owned());
        let key = key.cloned().unwrap_or_default();
        entries.push(Entry { label, icon, whose, key, does: Does::Open(page) });
    };
    page(t!("command.clips"), icons::FILM_STRIP, "", None, Page::Library);
    for (place, icon) in [(Place::Page, icons::STACK), (Place::Settings, icons::GEAR)] {
        for tab in super::pages::tabs(app, &place) {
            let is_group = tab.pages.len() > 1;
            for (to, name) in &tab.pages {
                let (Page::Own(slot) | Page::OwnSettings(slot)) = *to else { continue };
                let Some(added) = super::pages::added(&app.host, slot) else { continue };
                let label = if is_group { format!("{}: {name}", tab.title) } else { name.clone() };
                let whose = if *name == added.addon_name { "" } else { &added.addon_name };
                let key = added.contribution.key.as_ref();
                page(&label, super::own_icon(&added).unwrap_or(icon), whose, key, *to);
            }
        }
    }
    let settings = t!("settings.name");
    for section in Section::ALL {
        page(section.label(), icons::GEAR, settings, None, Page::Settings(section));
    }
    page(super::manage::list::TITLE.get(), icons::STACK, settings, None, Page::Addons);
    entries
}

/// Whether every word of `query` begins a word of the entry; the better matches are lower.
fn rank(entry: &Entry, query: &str) -> Option<usize> {
    let label = entry.label.to_lowercase();
    let all = format!("{label} {}", entry.whose.to_lowercase());
    let starts = |word: &str| all.split_whitespace().any(|own| own.starts_with(word));
    if !query.split_whitespace().all(starts) {
        return None;
    }
    Some(if label.starts_with(query) {
        0
    } else if query.split_whitespace().all(|word| label.contains(word)) {
        1
    } else {
        2
    })
}

enum Outcome {
    Stands,
    Closed,
    Picked(Does),
}

fn draw(app: &mut App, ctx: &Context, search: &mut Search) -> Outcome {
    let query = search.query.trim().to_lowercase();
    let mut found: Vec<(usize, Entry)> = entries(app)
        .into_iter()
        .filter_map(|entry| rank(&entry, &query).map(|rank| (rank, entry)))
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    let (up, down, enter) = ctx.input_mut(|input| {
        let mut took = |key| input.consume_key(Modifiers::NONE, key);
        (took(Key::ArrowUp), took(Key::ArrowDown), took(Key::Enter))
    });
    let last = found.len().saturating_sub(1);
    let moved = up || down;
    if up {
        search.at = search.at.checked_sub(1).unwrap_or(last);
    } else if down {
        search.at = if search.at >= last { 0 } else { search.at + 1 };
    }
    search.at = search.at.min(last);

    let id = Id::unique("bsp-app command search");
    let palette = theme::palette(ctx);
    let frame = style::popup_frame(&palette).inner_margin(PAD);
    let width = WIDTH.min(ctx.content_rect().width() - 2.0 * tokens::SPACE_XL);
    let rows_height = ROW * ROWS;
    let area = Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, TOP));
    let modal = Modal::new(id).area(area).frame(frame).backdrop_color(palette.scrim);
    let modal = modal.show(ctx, |ui| {
        ui.set_width(width - 2.0 * PAD);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let before = search.query.clone();
        let words = (t!("command.search"), SearchLook::Sidebar);
        let field = field::search_field(ui, &mut search.query, words, ui.available_width());
        if !std::mem::replace(&mut search.stood, true) {
            field.request_focus();
        }
        // The arrows choose in the rows_height and never leave the field.
        let keeps = EventFilter { vertical_arrows: true, ..EventFilter::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(field.id, keeps));
        if search.query != before {
            search.at = 0;
            ui.ctx().request_repaint();
        }
        ui.add_space(PAD);
        let mut picked = None;
        let area = ScrollArea::vertical().id_salt("commands").max_height(rows_height);
        area.min_scrolled_height(rows_height).auto_shrink([false, false]).show(ui, |ui| {
            for (index, (_, entry)) in found.iter().enumerate() {
                let is_chosen = index == search.at;
                let response = line(ui, index, entry, is_chosen);
                if is_chosen && moved {
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    picked = Some(index);
                }
            }
            if found.is_empty() {
                nothing(ui);
            }
        });
        picked
    });
    let picked = modal.inner.or((enter && !found.is_empty()).then_some(search.at));
    if let Some(picked) = picked {
        return Outcome::Picked(found.swap_remove(picked).1.does);
    }
    if modal.should_close() { Outcome::Closed } else { Outcome::Stands }
}

fn line(ui: &mut Ui, index: usize, entry: &Entry, is_chosen: bool) -> egui::Response {
    let palette = theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    response
        .widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, is_chosen, &entry.label));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    row::list_background(ui, &response, rect, is_chosen);
    let inner = rect.shrink2(vec2(tokens::GAP_10, 0.0));
    let ink = if is_chosen { palette.text_primary } else { palette.text_strong };
    let center = pos2(inner.left() + tokens::ICON / 2.0, inner.center().y);
    glyph::paint(ui, entry.icon, center, tokens::ICON, palette.text_secondary);
    let small = TypeRole::Small.font();
    let mut right = inner.right();
    for words in [&entry.key, &entry.whose] {
        if !words.is_empty() {
            let galley = ui_theme::text::line(
                ui,
                words,
                small.clone(),
                palette.text_secondary,
                inner.width() / 3.0,
            );
            right -= galley.size().x;
            let at = pos2(right, inner.center().y - galley.size().y / 2.0);
            ui.painter().galley(at, galley, palette.text_secondary);
            right -= tokens::SPACE_L;
        }
    }
    let left = inner.left() + tokens::ICON + tokens::GAP_10;
    let room = Rect::from_min_max(pos2(left, inner.top()), pos2(right, inner.bottom()));
    let words = (entry.label.as_str(), TypeRole::Field.font(), ink);
    elide::in_rect(ui, room, response.id.with(index), words, egui::Align::Min);
    response
}

fn nothing(ui: &mut Ui) {
    let palette = theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let words = t!("command.none");
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    let ink = palette.text_secondary;
    let galley = ui_theme::text::line(ui, words, TypeRole::Body.font(), ink, rect.width());
    let at = pos2(rect.left() + tokens::GAP_10, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);
}
