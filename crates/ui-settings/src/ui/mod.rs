//! The eight pages, drawn from one row table ([`table`]) that the search reads too ([`search`]).
//!
//! - **The head**: every page stands under the app's one page head
//!   (`ui_widgets::layout::panel::page_head_in`), fixed while the page scrolls: the page's title
//!   (22/700) on the head's middle line, where the sidebar's "Back to clips" and the window's
//!   caption buttons centre too; on Games the gallery's switch, on a game's page its way back, its
//!   tabs and its actions; "Search results" while the search holds a word.
//! - **A settings page** (every page but Games): its lines of groups, 20 apart; a line holds two
//!   equal columns 24 apart (`grid-template-columns: 1fr 1fr`), and a group is its title over
//!   one card ([`card`]) whose head is the group's hint and whose rows are 56 px with their
//!   controls at the right ([`bind`]). Under [`two_columns`] the columns stack, the right one
//!   under the left (UL-12, one step). The page's frame (head, padding, lines) is the add-on
//!   pages' too (`ui_widgets::layout::page`), and it fills the area's width.
//! - **Games**: the gallery ([`games`]) of the games with auto clips, the game that runs and the
//!   games the user added ([`add`]), and a game's own page ([`game`]): its banner, then under its
//!   tabs its auto clips (the targets table, the match modes and the fight rules) and its own
//!   Recording and Audio values, which are the Recording and Audio pages' rows bound to the game
//!   ([`lines`], [`bind`]); the pictures are the user's own, the Steam folder's, the game's
//!   built-in art or the program's icon ([`art`]).
//! - **A restart that waits**: while a game runs, a change that restarts its replay buffer is not
//!   saved until the user says so; a bar under the page says what Apply does ([`hold`]).
//! - **The search**: while the sidebar's search holds a word, the area shows every row on every
//!   page that the words find, live, grouped by page ([`search`]).
//! - **About**: the app's own head (its mark, name and version, the build line, the publisher)
//!   over the page's lines of groups, its licences and the rows for bug reports ([`about`]); the
//!   third-party licences in a dialog of their own (`about::licences`), and the activity log in
//!   the dialog that its Activity row opens (`about::activity`).
//! - **Sharper regions**: the board the row's Edit opens over the page (`bind::regions`).
//! - **Keys to record**: the drawing of the board its row's Edit opens (`bind::input`).
//! - **Export**: the export presets and the Exports folder, a page of its own layout ([`export`]).
//! - **Add-ons on a page** ([`areas`]): each page is an area they stand beside, around or instead
//!   of, under its head.
//! - **Overlay editor**: a page of its own in the area's place while it is open, with its way back
//!   to the page it opened from (`bind::overlay`).
//!
//! Each page has a scroll offset of its own while another shows (UI-09). `SettingsPage::open`
//! scrolls the group that holds a section to the top, and the keyboard focus scrolls into view
//! (egui scrolls to nothing by itself).

pub(crate) mod about;
pub(crate) mod areas;
pub(crate) mod art;
pub(crate) mod bind;
mod card;
pub(crate) mod controls;
pub(crate) mod export;
pub(crate) mod game;
pub(crate) mod games;
pub(crate) mod hold;
pub(crate) mod search;
pub(crate) mod table;

use std::sync::mpsc::Receiver;

use bsp_model::game::GameId;
use bsp_model::settings::{RateControl, Settings};
use bsp_model::units::Bitrate;
use egui::style::ScrollAnimation;
use egui::{Align, Id, Rect, Ui, UiBuilder, pos2, vec2};
use ui_base::platform::PickedFolder;
use ui_theme::theme::motion;
use ui_theme::theme::tokens;
use ui_view::Painter;
use ui_widgets::focus;
use ui_widgets::layout::panel;

use crate::logic::fields::Field;
use crate::page::{Page, Section, SettingsPage};
use areas::Here;
use games::add;

/// The page's frame, shared with the add-on pages (`ui_widgets::layout::page`).
pub(crate) use ui_widgets::layout::page::{
    CARD_MIN, COLUMN_GAP, LINE_GAP, PAD_SIDE, PAD_TOP, columns, split,
};

/// The narrowest width that keeps two columns of cards.
pub(crate) fn two_columns() -> f32 {
    ui_widgets::layout::page::two_columns(CARD_MIN)
}

/// The quality level a switch from bitrate starts at (our own number: visually lossless for
/// most games at NVENC's scale).
const START_QUALITY: u8 = 20;
/// The bitrate "Custom bitrate" starts at before the user set one: Balanced's on the picture the
/// presets were measured on (`RatePreset`).
const START_BITRATE: Bitrate = Bitrate::from_mbps(60);

/// What the page remembers between frames that is not a setting.
pub(crate) struct View {
    /// The section to scroll to the top the next time its page shows, until a pass egui keeps.
    pub target: Option<Section>,
    /// The control a fix moves the keyboard focus to.
    pub focus: Option<Field>,
    /// The focused widget at the last look, to scroll only when it changes.
    pub focused: Option<Id>,
    /// What the port field holds while the user types.
    pub port: String,
    /// The clip folder's field while it shows (a picker that did not open).
    pub folder: Option<FolderEdit>,
    /// Rows show their info mark (the setup, `bind::setup::explain`).
    pub explains: bool,
    /// Where the folder picker's answer arrives while it stands open (Change).
    pub picking: Option<Receiver<PickedFolder>>,
    /// The value of the rate mode not in use, to switch back to it.
    pub bitrate: Bitrate,
    pub quality: u8,
    /// The activity log's dialog.
    pub activity: about::activity::Dialog,
    /// The licences dialog.
    pub licences: about::licences::Licences,
    /// The game whose page shows on Games; `None` shows the gallery.
    pub game: Option<GameId>,
    /// The game whose page showed last, ringed in the gallery.
    pub last_game: Option<GameId>,
    /// The tab a game's page shows.
    pub tab: game::Tab,
    /// The game page's head had no room for its tabs this frame: they stand under it.
    pub tabs_below: bool,
    /// The Add a game dialog.
    pub add: add::AddGame,
    /// The picture picker of a game's own picture, while it stands open.
    pub picture: game::picture::Choosing,
    /// The Sharper regions board.
    pub regions: bind::regions::Board,
    /// The board of the keys to record.
    pub input_keys: bind::input::KeysBoard,
    /// The overlay editor page.
    pub overlay: bind::overlay::Board,
    /// The area the page that shows is, for when the user leaves it (`areas`).
    pub area: Option<&'static str>,
    /// How high the page that shows was when it was drawn last, while add-ons stand in it (`areas`).
    pub high: Option<(Page, f32)>,
    /// The Export section's chosen preset, its Undo and the Exports folder's use ([`export`]).
    pub export: export::ExportView,
}

impl View {
    pub(crate) fn new(settings: &Settings, spawner: ui_base::runtime::Spawner) -> Self {
        let (bitrate, quality) = match settings.recording.rate_control {
            RateControl::Bitrate(rate) => (rate, START_QUALITY),
            RateControl::Preset(_) => (START_BITRATE, START_QUALITY),
            RateControl::Quality(level) => (START_BITRATE, level),
        };
        Self {
            target: None,
            focus: None,
            focused: None,
            port: settings.integrations.gsi_port.to_string(),
            folder: None,
            explains: false,
            picking: None,
            bitrate,
            quality,
            activity: about::activity::Dialog::Closed,
            licences: about::licences::Licences::default(),
            game: None,
            last_game: None,
            tab: game::Tab::AutoClips,
            tabs_below: false,
            add: add::AddGame::default(),
            picture: game::picture::Choosing::default(),
            regions: bind::regions::Board::default(),
            input_keys: bind::input::KeysBoard::default(),
            overlay: bind::overlay::Board::default(),
            area: None,
            high: None,
            export: export::ExportView::new(spawner),
        }
    }

    /// Shows the page of `game` at `tab` (a tile, a game the user added); the dialog closes.
    pub(crate) fn open_game(&mut self, game: &GameId, tab: game::Tab) {
        self.game = Some(game.clone());
        self.last_game = Some(game.clone());
        self.tab = tab;
        self.add.close();
    }
}

/// The clip folder's field: what it holds, and whether it takes the focus on its next frame.
pub(crate) struct FolderEdit {
    pub text: String,
    pub focus: bool,
}

/// Draws `which` (or the search's results for `query`) into the space left in `ui`; `painter` draws
/// what add-ons have on the page and over a clip.
pub(crate) fn page(
    ui: &mut Ui,
    page: &mut SettingsPage,
    (which, query): (Page, &str),
    painter: &mut Painter<'_>,
    now: f64,
) {
    bind::take_picked(page, now);
    add::take_picked(page, ui.ctx());
    game::picture::take_picked(page, ui.ctx());
    // The bar of a restart that waits takes the area's foot; the page above it keeps its place
    // and its scroll offset.
    let room = ui.available_rect_before_wrap();
    let bar = page.live.is_held().then(|| hold::rect(room));
    let above = bar.map_or(room, |bar| Rect::from_min_max(room.min, pos2(room.right(), bar.top())));
    let mut body = ui.new_child(UiBuilder::new().max_rect(above));
    page.added.part_at = None;
    // The overlay page takes the page's place while it is open (`bind::overlay`).
    if bind::overlay::show(&mut body, page, (which, query), painter, now) {
        areas::left(page, painter.places);
    } else {
        scrolling(&mut body, page, (which, query), (above, painter), now);
    }
    if let Some(bar) = bar {
        hold::show(ui, page, bar, now);
    }
    ui.advance_cursor_after_rect(room);
    about::activity::show(ui, page);
    about::licences::show(ui, page);
    add::show(ui, page, now);
    bind::regions::show(ui, page, which, now);
    bind::input::show(ui, page, which, now);
    if !ui.ctx().will_discard() && page.view.target.is_some_and(|target| target.page() == which) {
        page.view.target = None;
    }
}

/// The page head over the scrolling page, in `above` (module doc).
fn scrolling(
    body: &mut Ui,
    page: &mut SettingsPage,
    (which, query): (Page, &str),
    (above, painter): (Rect, &mut Painter<'_>),
    now: f64,
) {
    let here = Here::of(body, page, (which, query), painter, above.width(), now);
    let has_own = here.as_ref().is_none_or(|here| here.has_own);
    let salt = match table::normalized(query) {
        Some(_) => "ui-settings search".to_owned(),
        None => format!("ui-settings {which:?}"),
    };
    let band = Rect::from_min_size(above.min, vec2(above.width(), tokens::HEADER_HEIGHT));
    panel::page_head_in(body, band, |ui| head(ui, page, (which, query), has_own, now));
    let rest = Rect::from_min_max(pos2(above.left(), band.bottom()), above.max);
    let mut below = body.new_child(UiBuilder::new().max_rect(rest));
    let has_tabs = which == Page::Games && here.is_some() && has_own;
    page.added.part_at = if has_tabs { game::part(&below, page) } else { None };
    let is_part = page.added.part_at.is_some();
    let mut area = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        follow_focus(ui, &mut page.view);
        if let Some(query) = table::normalized(query) {
            search::show(ui, page, &query, now);
        } else if which == Page::Games && page.view.game.is_none() {
            games::show(ui, page, now);
        } else if let Some(here) = &here {
            here.show(ui, page, painter, now);
        }
    };
    if !is_part {
        ui_widgets::layout::page::area(&salt).show(&mut below, &mut area);
    }
}

/// A page of the first start's setup (`bind::setup`) at `ui`'s cursor.
pub(crate) fn setup(ui: &mut Ui, page: &mut SettingsPage, which: bind::setup::SetupPage, now: f64) {
    follow_focus(ui, &mut page.view);
    bind::take_picked(page, now);
    if which == bind::setup::SetupPage::Extras {
        page.free.want(ui.ctx(), page.paths.clips_dir(), now);
    }
    bind::setup::show(ui, page, which, now);
}

/// The page head's row of `which` (module doc): the page's title, the search's, a game page's
/// own head (its way back, tabs and actions, the way back alone where an add-on's page shows
/// instead), or the gallery's title with Detection.
fn head(
    ui: &mut Ui,
    page: &mut SettingsPage,
    (which, query): (Page, &str),
    has_own: bool,
    now: f64,
) {
    if table::normalized(query).is_some() {
        panel::head_title(ui, search::TITLE.get());
    } else if which == Page::Games {
        if !has_own {
            game::head::back_alone(ui, page);
        } else if let Some(game) = page.view.game.clone() {
            game::head(ui, page, &game, now);
        } else {
            panel::head_title(ui, which.label());
            games::detection::head_button(ui, page, now);
        }
    } else {
        panel::head_title(ui, which.label());
    }
}

/// The lines of groups of `which`, [`LINE_GAP`] apart: a settings page's at the top of its page,
/// a game's own Recording or Audio values under its banner.
pub(crate) fn lines(ui: &mut Ui, page: &mut SettingsPage, which: Page, now: f64) {
    let lines = table::groups_of(which).map(|group| group.line + 1).max().unwrap_or(0);
    for line in 0..lines {
        let side = |right: bool| {
            let mut groups =
                table::groups_of(which).filter(|group| group.line == line && group.right == right);
            groups.find(|group| table::has_rows(page, group))
        };
        let (left, right) = (side(false), side(true));
        if left.is_none() && right.is_none() {
            continue;
        }
        if line > 0 {
            ui.add_space(LINE_GAP);
        }
        columns(
            ui,
            page,
            CARD_MIN,
            |ui, page: &mut SettingsPage| {
                if let Some(group) = left {
                    bind::group(ui, page, group, now);
                }
            },
            right.map(|group| {
                move |ui: &mut Ui, page: &mut SettingsPage| bind::group(ui, page, group, now)
            }),
        );
    }
}

/// Scrolls `rect` (a group's title) to the top while `section` is the target.
pub(crate) fn anchor(ui: &Ui, page: &SettingsPage, section: Option<Section>, rect: Rect) {
    if section.is_some() && page.view.target == section {
        let lead = f32::from(PAD_TOP);
        let at = Rect::from_min_size(rect.min - vec2(0.0, lead), rect.size());
        ui.scroll_to_rect_animation(at, Some(Align::TOP), animation(ui));
    }
}

/// Scrolls the newly focused widget into view while the user moves with the keyboard.
fn follow_focus(ui: &Ui, view: &mut View) {
    let ctx = ui.ctx();
    let focused = ctx.memory(egui::Memory::focused);
    if focused == view.focused {
        return;
    }
    view.focused = focused;
    let Some(own) = ui_theme::keys::focused(ctx) else {
        return;
    };
    let clip = ui.clip_rect();
    let is_on_page = clip.x_range().contains(own.rect.center().x);
    if focus::is_visible(ctx) && is_on_page && !clip.contains_rect(own.rect) {
        ui.scroll_to_rect_animation(own.rect.expand(tokens::SPACE_L), None, animation(ui));
    }
}

fn animation(ui: &Ui) -> ScrollAnimation {
    if motion::is_on(ui.ctx()) { ui.style().scroll_animation } else { ScrollAnimation::none() }
}
