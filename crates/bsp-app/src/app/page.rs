//! The page in the window (`frame`): the library with its head and the notice, an add-on's page,
//! Settings with its sidebar, or the stage's Viewer or Trim over them. Drawing carries nothing out:
//! what the user asked for comes back in [`PageOut`].

use backspin_contract::place::Place;
use bsp_model::game::GameId;
use egui::{CentralPanel, Frame, Rect, Ui, UiBuilder, Vec2, pos2};
use ui_editor::EditorAction;
use ui_library::View;
use ui_theme::theme::{self, tokens};
use ui_view::{NoParts, Painter};
use ui_widgets::layout::{self, settle};

use super::host::parts::AppParts;
use super::host::saved::Notes;
use super::nav::{Move, Page, Section};
use super::notice::Alert;
use super::{App, addons, frame, host, notice, quick, retention, setup};

/// What the frame, the page or the editor asked for this frame.
#[derive(Default)]
pub(super) struct PageOut {
    /// The gear, a sidebar item, "Back to clips" or the sidebar's support link.
    pub(super) nav: Option<frame::sidebar::Asked>,
    pub(super) notice: Option<notice::Choice>,
    pub(super) library: Vec<ui_library::Action>,
    pub(super) settings: Option<ui_settings::Action>,
    pub(super) editor: Vec<EditorAction>,
    /// What the Add-ons page or an add-on's asked.
    pub(super) host: Option<host::manage::list::Asked>,
    /// What the card of a storage's page asked.
    pub(super) moves: Option<addons::ui::move_card::Asked>,
    /// The library head's state button, which opens the quick settings (`quick`).
    pub(super) state: Option<egui::Response>,
}

/// The page from the window's top, its head the title bar (`frame`): the library or
/// Settings, or the stage's page over them once a clip is open; the editor takes its
/// finished jobs either way.
pub(super) fn show(app: &mut App, ui: &mut Ui) -> PageOut {
    let palette = theme::palette(ui.ctx());
    app.pointer.update(ui.ctx());
    CentralPanel::no_frame()
        .frame(Frame::new().fill(palette.frame))
        .show(ui, |ui| {
            let mut out = PageOut::default();
            let body = ui.max_rect();
            if app.setup.is_some() {
                out.settings = setup::show(app, ui, body);
                // Opened again from the settings, it stands over work that goes on.
                if app.ui_state.setup_seen {
                    poll_library(app, ui.ctx(), &mut out);
                    out.editor = app.stage.poll(ui, &mut app.toasts);
                }
                app.preview.end_frame();
                return out;
            }
            let is_open = app.stage.is_open();
            let reveal = frame::reveal(ui.ctx(), is_open);
            // Behind the reveal, and under the Viewer, the library still stands where it was
            // (UL-10); under the Viewer it takes neither the pointer nor the keys.
            let is_over = app.stage.stands_over();
            let page = app.history.current();
            if !matches!(page, Page::Settings(_)) {
                app.settings.left(&app.host.places);
            }
            let has_page = !is_open || reveal < 1.0 || is_over;
            if !(has_page && page == Page::Library) {
                app.library.left(&app.host.places);
            }
            if has_page {
                let mut under = ui.new_child(UiBuilder::new().id_salt("page under the stage"));
                if is_open {
                    frame::behind(&mut under);
                }
                match page {
                    Page::Library => show_library(app, &mut under, body, &mut out),
                    Page::Own(slot) => {
                        poll_library(app, ui.ctx(), &mut out);
                        show_own(app, &mut under, body, slot, &mut out);
                    }
                    page => {
                        poll_library(app, ui.ctx(), &mut out);
                        show_settings(app, &mut under, body, page, &mut out);
                    }
                }
            }
            if is_open {
                show_stage(app, ui, (body, frame::View { t: reveal, is_over }), &mut out);
            } else {
                out.editor = app.stage.poll(ui, &mut app.toasts);
                // Toasts stand in the page's corner, never over the title bar (UL-14).
                let mut parts = AppParts::new(&app.library);
                let painter = Painter::new(&app.host.places, &mut app.pictures, &mut parts)
                    .with_players(&mut app.players);
                let notes = Notes::new(painter, &app.library);
                app.exports.show_with(ui, (&mut app.toasts, notes), body);
                let done = parts.done();
                host::parts::run(app, ui.ctx(), done);
            }
            app.preview.end_frame();
            out
        })
        .inner
}

/// The stage over `body`, as its `view` stands.
fn show_stage(app: &mut App, ui: &mut Ui, (body, view): (Rect, frame::View), out: &mut PageOut) {
    let now = ui.input(|input| input.time);
    let open = app.stage.editor().clip();
    let job = open.and_then(|entry| app.trims.line(&app.addons, entry.id, now));
    // A trim's line says what the copy does; the header's line rests meanwhile.
    let line = open.filter(|_| job.is_none()).and_then(|entry| {
        let is_here = app.library.is_here(entry.id);
        addons::ui::copy_line(ui.ctx(), &app.addons, entry, is_here)
    });
    app.stage.set_copy_lines(line, job);
    app.stage.set_covered(app.host.asks.is_open());
    app.stage.follow(&app.library);
    poll_library(app, ui.ctx(), out);
    let (stage, notes) = (&mut app.stage, (&mut app.toasts, &mut app.exports));
    let mut parts = AppParts::new(&app.library);
    let painter = Painter::new(&app.host.places, &mut app.pictures, &mut parts)
        .with_players(&mut app.players);
    let show = |ui: &mut Ui| stage.show(ui, notes, (painter, &app.library));
    out.editor = frame::stage_view(ui, body, view, show);
    let done = parts.done();
    host::parts::run(app, ui.ctx(), done);
}

/// The library's reads and writes go on while another page stands in its place.
fn poll_library(app: &mut App, ctx: &egui::Context, out: &mut PageOut) {
    let settings = app.settings.settings();
    let (hotkeys, recording) = (&settings.hotkeys, &settings.recording);
    let mut view = View::new(&app.background, &mut app.toasts, hotkeys, recording);
    app.library.poll(ctx, &mut view);
    out.library.append(&mut view.actions);
}

/// The library page in `rect`: its head, the notice under it and the library.
fn show_library(app: &mut App, ui: &mut Ui, rect: Rect, out: &mut PageOut) {
    let pages = host::pages::tabs(app, &Place::Page);
    let alerts: &[Alert] = if app.words.hidden.is_some() { &[] } else { &app.words.alerts };
    let settings = app.settings.settings();
    let copies = addons::ui::HostCopies {
        addons: &app.addons,
        trims: &app.trims,
        deletes: &app.addons_kept.deletes,
    };
    let recordings = |game: &GameId| settings.recording_for(game);
    let view = View::new(&app.background, &mut app.toasts, &settings.hotkeys, &settings.recording)
        .with_library(settings.library)
        .with_exports(&settings.export.presets)
        .with_recordings(&recordings)
        .with_preview(&mut app.preview)
        .with_copies(&copies)
        .with_fill(!app.stage.is_open() && !retention::game_may_run(&app.link))
        .with_pointer(app.pointer.has_come() && ui.is_enabled());
    let state = quick::state_line(&app.words.state, &app.settings);
    let (library, state) = (&mut app.library, state.as_ref());
    let mut addons = frame::AddonHead {
        host: &app.host,
        pages: &pages,
        current: Page::Library,
        pictures: &mut app.pictures,
    };
    let mut page = ui.new_child(UiBuilder::new().id_salt("library page").max_rect(rect));
    page.set_clip_rect(rect.intersect(ui.clip_rect()));
    page.spacing_mut().item_spacing = Vec2::ZERO;
    let quick = (state, app.quick.is_open());
    let head = frame::library_head(&mut page, quick, Some(&mut *library), &mut addons);
    out.take_head(head, app.section);
    let pad = tokens::PAGE_PAD_LIBRARY;
    let under = Rect::from_min_max(pos2(rect.left() + pad, page.cursor().top()), rect.max);
    let mut top = page.new_child(UiBuilder::new().max_rect(under.with_max_x(rect.right() - pad)));
    top.spacing_mut().item_spacing = Vec2::ZERO;
    out.notice = settle::height(&mut top, notice::id(), true, |ui| {
        if alerts.is_empty() {
            return None;
        }
        ui.add_space(tokens::SPACE_L);
        notice::show(ui, alerts)
    });
    let below = Rect::from_min_max(pos2(rect.left(), top.cursor().top()), rect.max);
    let mut parts = NoParts;
    let painter = Painter::new(&app.host.places, &mut app.pictures, &mut parts)
        .with_players(&mut app.players);
    let mut view = view.with_painter(painter);
    view.is_covered = app.host.asks.is_open();
    ui_widgets::within(&mut page, below, |ui| library.show(ui, &mut view));
    out.library = view.actions;
}

/// An add-on's page in `rect`, under the library's head.
fn show_own(app: &mut App, ui: &mut Ui, rect: Rect, slot: host::Slot, out: &mut PageOut) {
    let mut page = ui.new_child(UiBuilder::new().id_salt("page of an add-on").max_rect(rect));
    page.set_clip_rect(rect.intersect(ui.clip_rect()));
    page.spacing_mut().item_spacing = Vec2::ZERO;
    let pages = host::pages::tabs(app, &Place::Page);
    let state = quick::state_line(&app.words.state, &app.settings);
    let mut addons = frame::AddonHead {
        host: &app.host,
        pages: &pages,
        current: Page::Own(slot),
        pictures: &mut app.pictures,
    };
    let quick = (state.as_ref(), app.quick.is_open());
    let head = frame::library_head(&mut page, quick, None, &mut addons);
    out.take_head(head, app.section);
    let below = rect.with_min_y(page.cursor().top());
    let tab = pages.iter().find(|tab| tab.has(Page::Own(slot)));
    let picked = host::pages::body(app, &mut page, below, slot, tab);
    if let Some(page) = picked {
        out.nav = Some(Move::Open(page).into());
    }
}

/// Settings in `rect` at `current`: the sidebar and ui-settings' page, or what the
/// sidebar's search finds on every page; the Add-ons page; or an add-on's page.
fn show_settings(app: &mut App, ui: &mut Ui, rect: Rect, current: Page, out: &mut PageOut) {
    let (bar, content) = frame::sidebar::split(rect, app.ui_state.sidebar_width);
    let found = app.settings.finds(&app.settings_query);
    let items = host::pages::tabs(app, &Place::Settings);
    let moves = addons::ui::places::found_move(app);
    let query = (&mut app.settings_query, found.as_slice(), moves);
    let tips = ui_settings::asks_for_tips(&app.settings);
    out.nav = frame::sidebar::show(ui, bar, current, query, (&items, tips));
    let mut page = ui.new_child(UiBuilder::new().id_salt(current).max_rect(content));
    page.set_clip_rect(content.intersect(ui.clip_rect()));
    match current {
        Page::Settings(section) => {
            host::games::follow(app);
            let mut parts = host::parts::AppParts::new(&app.library);
            let mut painter = Painter::new(&app.host.places, &mut app.pictures, &mut parts)
                .with_players(&mut app.players);
            let (settings, link) = (&mut app.settings, &app.link);
            out.settings =
                settings.show(&mut page, section, &app.settings_query, link, &mut painter);
            let done = parts.done();
            host::parts::run(app, ui.ctx(), done);
            host::games::show(app, &mut page);
            host::keys::take(app);
        }
        Page::Addons => show_addons(app, &mut page, content, out),
        Page::OneAddon(slot) => show_form(app, &mut page, content, slot, out),
        Page::OwnSettings(slot) => {
            let card = addons::ui::move_card::of(app, current);
            let tab = items.iter().find(|tab| tab.has(current));
            let (below, picked) = host::pages::own_head(&mut page, content, (&app.host, slot), tab);
            if let Some(page) = picked {
                out.nav = Some(Move::Open(page).into());
            }
            (out.host, out.moves) =
                host::pages::settings_page(app, &mut page, below, (slot, card.as_ref()));
        }
        Page::Library | Page::Own(_) => {}
    }
    // Over the section, whose padding it reaches into.
    frame::sidebar::line(ui, rect, &mut app.ui_state.sidebar_width);
}

/// The Add-ons page.
fn show_addons(app: &mut App, page: &mut Ui, content: Rect, out: &mut PageOut) {
    app.host.start();
    let (body, asked) = host::manage::arrivals::head(page, content, app.host.setup.is_some());
    let mut below = page.new_child(UiBuilder::new().max_rect(body));
    let known = app.host.places.addons();
    let shown = known.iter().map(|addon| {
        let status = addon.storage.as_deref().and_then(|id| app.addons.status(id));
        let page = host::page_of(&mut app.host, &addon.package.id);
        let game = addon.package.setup.games.iter().find_map(|game| bsp_games::id_of(game));
        let picture = game
            .and_then(|game| ui_settings::quick::game_art(&mut app.settings, below.ctx(), &game));
        host::manage::list::Shown { addon, page, status, picture }
    });
    let shown = shown.collect();
    let state = (&app.host.state(), app.host.places.is_known());
    out.host = host::manage::list::show(&mut below, shown, state).or(asked);
}

/// The settings of an add-on that brings no page for them (`host::manage::values`).
fn show_form(app: &mut App, page: &mut Ui, content: Rect, slot: host::Slot, out: &mut PageOut) {
    app.host.start();
    let addons = app.host.places.addons();
    let (id, _) = app.host.name_of(slot);
    let Some(addon) = addons.iter().find(|addon| addon.package.id == id) else { return };
    let body = host::pages::settings_head(page, content, &addon.package.name);
    let mut below = page.new_child(UiBuilder::new().max_rect(body));
    let drafts = &mut app.host.drafts;
    layout::page::area("add-on settings").id_salt(slot).show(&mut below, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let changed = host::manage::values::show(ui, drafts, addon);
        out.host = changed.map(host::manage::list::Asked::Values);
    });
}

impl PageOut {
    /// What the user did in the library's head; the gear opens Settings at `section`.
    fn take_head(&mut self, head: frame::Head, section: Section) {
        if head.gear {
            self.nav = Some(Move::Open(Page::Settings(section)).into());
        }
        if let Some(page) = head.page {
            self.nav = Some(Move::Open(page).into());
        }
        self.state = head.state;
    }
}
