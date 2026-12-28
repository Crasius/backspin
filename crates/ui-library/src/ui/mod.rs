//! The library page's view: the head's controls, one wall of tiles grouped by day with each day's
//! best clip big, the sticky day line and the date rail, the hover overlay with the cut preview,
//! the clip menu, the details panel, the states when there is no tile, and the delete dialog. It
//! draws from the model and the derived view and never writes them: the user's changes go back to
//! the page as a list (`Page::changes`), and what the app carries out leaves as [`Action`]s in the
//! [`View`].
//!
//! - `head`: the search and the filter button (or the selection bar), drawn into the app's
//!   56 px head between its name and its status; `filters`: the filter's button, its popover
//!   and the chips of the active filters over the wall.
//!   `head::look`: the head's View button, the clip size and the matches in one line.
//! - `grid`: the virtualised wall by day, its scroll anchor, the sticky day line and the
//!   skeleton; `layout` its geometry; `tile` one tile with its hover look and keys; `picture`
//!   the tile's picture (stored picture, its blurred stand-in, the veil of a clip that cannot
//!   play); `grid::tile_size` the tile size the wall's Ctrl+wheel and keys step; `hover` the rest
//!   that tells a look from a fly-over and the overlay that plays the cut; `rail` the date rail,
//!   its bubble and Back to today; `menu` the clip menu.
//! - `details`: the details panel at the right (name, tags, favourite, details, Previous and
//!   Next).
//! - `states`: the empty library, no favourites and no match, each with its way on (the filter
//!   to drop, in one click);
//!   `dialog`: the delete confirmation, of one clip or of the selection, and an add-on's
//!   question before its entry runs.
//! - `card`: where a card's clip is (its mark), what the add-ons offer for it ([`Copies`]), and
//!   what the user asked of a card.
//! - `select`: the multi-selection's keys (Ctrl+A, Escape) and the selection bar the head shows
//!   while any clip is selected; a selected clip's menu and keys act on the selection (`menu`), its
//!   Add tag through `select::tagging`.
//! - `collections`: the user's collections: the rail at the wall's left, the picked collection's
//!   title and rule line over the wall, the quick add (C), the drops on the rail, the delete
//!   question, and the tiles' drag out of the window as files.
//!
//! Keyboard: Tab and the arrow keys move between the head's controls and the tiles, a tile being
//! one stop. The filter's popover has its own keys (`filters::popover`). On a tile Enter plays, I
//! opens the details, F2 renames, T adds a tag, F stars, Ctrl+C copies the file, X opens its menu
//! at Export's presets, Delete asks to delete, and Shift+F10 or the Menu key opens its menu; Space
//! selects it and Shift+arrows extend the selection. On a clip of a selection of two or more the
//! keys of its menu's entries act on every selected clip as the entries do, or rest where they rest
//! (`menu`); Enter still plays the clip. While the details panel is open, Up and Down move to the
//! previous and next clip outside a text field. Ctrl+A selects every clip shown and Escape clears
//! the selection, outside a text field. Ctrl+F goes to the search, Escape in it clears it. Over the
//! wall Ctrl+wheel and Ctrl+Plus/Minus make the tiles larger or smaller and Ctrl+0 brings back
//! Medium (`grid::tile_size`).
//!
//! Under the Viewer the app draws the page in a disabled `Ui`: it keeps its scroll and its state
//! but takes no pointer, no focus and none of these keys.

mod card;
mod collections;
mod details;
mod dialog;
mod filters;
mod grid;
mod head;
mod hover;
pub mod layout;
mod menu;
mod picture;
mod rail;
mod select;
mod states;
mod tile;

use std::path::{Path, PathBuf};

use bsp_model::clip::preview::PreviewPiece;
use bsp_model::clip::tags::TagIndex;
use bsp_model::collection::CollectionId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{
    ExportPreset, HotkeySettings, LibraryGroups, LibrarySettings, PresetId, RecordingSettings,
    Template, TileSize,
};
use bsp_model::time::{Clock, TimeSpan, WallTime};
use bsp_store::library::ClipEntry;
use egui::{Rect, Ui};
use ui_base::runtime::Background;
use ui_theme::toasts::Toasts;

use crate::logic::derived::Derived;
use crate::logic::filter::Filter;
use crate::logic::history::History;
use crate::logic::selection::Selection;
use crate::logic::words::Day;
use crate::logic::{Change, Model};
use crate::shelf::Shelf;
use crate::thumbs::ThumbStore;

pub use self::card::portrait::texture as portrait;
pub use self::card::{
    Answer, Confirm, Copies, DELETE_REMOTE, Group, Live, Offer, Played, SharedClip, Upload,
    Variant, icon_of as upload_icon,
};
pub use self::collections::panes::Panes;
pub use self::grid::DrawnCard;
pub use self::head::HEAD_DRAG_ROOM;
pub use self::rail::RailDrawn;

/// The settings the page links to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    /// The save-clip hotkey: the empty library's way on when none is set.
    Hotkeys,
    /// The folder new clips go to: the empty library's Change folder.
    ClipFolder,
    /// The add-ons: the way on from a clip that needs its add-on.
    Addons,
}

/// An add-on's entry the user picked for a clip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddonAsk {
    pub clip: ClipId,
    pub addon: String,
    pub action: String,
    /// The answer to the add-on's question, when it asked one.
    pub choice: Option<String>,
    /// The delete dialog's "also there": once the copy is deleted, the app deletes the clip
    /// here too ([`crate::Library::delete_here`]).
    pub then_delete: bool,
}

impl AddonAsk {
    pub fn of(clip: ClipId, offer: &Offer, choice: Option<String>) -> Self {
        Self {
            clip,
            addon: offer.addon.clone(),
            action: offer.action.clone(),
            choice,
            then_delete: false,
        }
    }
}

/// What the user asked of the app this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// A click or Enter on a tile, or Play in its menu: open it in the viewer.
    Open(ClipId),
    /// Trim in the clip menu: open it in the trim editor.
    Trim(ClipId),
    /// Split into clips in a recording's menu: the app cuts the clips its game's auto clip rules
    /// make of it beside it, and the recording stays.
    Split(ClipId),
    /// The pointer rested on a tile: load its first frames ahead of an open (US-01).
    Prefetch(ClipId),
    /// The pointer left a tile whose clip it loaded ahead: let that clip go (UM-02).
    LetGo(ClipId),
    /// Show the videos in Explorer, selected: one clip's, or a selection's, all in one folder
    /// (`menu`, The menu of a selected clip).
    RevealInFolder(Vec<PathBuf>),
    /// Copy file (Ctrl+C): put the videos on the clipboard as files, to paste into Explorer or a
    /// chat (`bsp_store::library::copy_to_clipboard`).
    CopyFiles(Vec<PathBuf>),
    /// A drag of tiles left the window: the app drags these videos on as files, into a browser, a
    /// chat app or Explorer (`bsp_store::library::drag_out`). The page let go of its own drag.
    DragFiles(Vec<PathBuf>),
    /// A preset under the clip menu's Export: these clips, whole, in the wall's order, each with
    /// every sound track as it is. The app asks its export queue for one each.
    Export {
        clips: Vec<ClipId>,
        preset: PresetId,
    },
    /// "Edit presets…" under Export: Settings, Export.
    EditPresets,
    /// A template under the clip menu's Re-encode: these clips, in the wall's order, here or only
    /// on a copy, re-encoded in place. The app asks once, then runs them one by one.
    Recode {
        clips: Vec<ClipId>,
        template: Template,
    },
    /// Open a folder in Explorer: the folder of a clip that cannot play.
    OpenFolder(PathBuf),
    OpenSettings(SettingsSection),
    /// The page wrote these to disk; the app updates what else shows the clip.
    Favourite(ClipId, bool),
    Rename(ClipId, String),
    Delete(ClipId),
    /// A clip's menu or its delete dialog opened: ask the add-ons what they offer for these
    /// clips ([`Copies::offers`]), the clip itself first and, for the menu of a selected clip,
    /// every other selected clip in the wall's order. Answers for other clips are old.
    AskOffers(Vec<ClipId>),
    /// Run an add-on's entry.
    Addon(AddonAsk),
    /// Ctrl+wheel or Ctrl+Plus/Minus/0 over the wall chose this tile size: the app saves it as
    /// General > Library > Tile size. The wall shows it already.
    TileSize(TileSize),
    /// The head's View button: whether each match stands in one line (General > Library).
    MatchLine(bool),
}

/// Where a muted `ui_player::Player` plays the hover overlay's cut once the pointer rested on a
/// tile. The app passes one; the page asks it to paint the overlay's picture and to let go when the
/// pointer leaves.
pub trait HoverPreview {
    /// Plays `pieces` of `clip` one after the other in a loop, muted, into `frame` (the
    /// overlay's picture, clipped to it); the moment in the clip of the frame it shows, for the
    /// overlay's piece bars and time, or `None` while it has no frame yet, so the overlay shows
    /// the stored picture underneath.
    fn paint(
        &mut self,
        ui: &mut Ui,
        clip: &ClipEntry,
        pieces: &[PreviewPiece],
        frame: Rect,
    ) -> Option<TimeSpan>;
    /// The pointer left the tile: stop and free the decoder.
    fn release(&mut self);
}

/// What one frame of the page borrows from the app, and the actions it collects for it.
pub struct View<'a> {
    pub background: &'a Background,
    pub toasts: &'a mut Toasts,
    /// The empty library names the save-clip hotkey.
    pub hotkeys: &'a HotkeySettings,
    /// The empty library names the length a save keeps.
    pub recording: &'a RecordingSettings,
    /// The wall's choices (General > Library): the best clip big, the hover preview, the tile
    /// size.
    pub library: LibrarySettings,
    pub preview: Option<&'a mut dyn HoverPreview>,
    /// What the add-ons say about clips; without it a clip only on a copy needs its add-on.
    pub copies: Option<&'a dyn Copies>,
    /// Whether the user brought the pointer to where it stands; a pointer the window came to lie
    /// under rests on no tile (`hover::rest`).
    pub has_pointer_come: bool,
    /// The export presets in menu order: the clip menu's Export; none without them.
    pub exports: &'a [ExportPreset],
    /// The recording settings a game runs on now: the clip menu's Re-encode; without them Re-encode
    /// is not offered.
    pub recordings: Option<menu::Recordings<'a>>,
    /// The app carries these out after the frame, in order.
    pub actions: Vec<Action>,
}

impl<'a> View<'a> {
    pub fn new(
        background: &'a Background,
        toasts: &'a mut Toasts,
        hotkeys: &'a HotkeySettings,
        recording: &'a RecordingSettings,
    ) -> Self {
        Self {
            background,
            toasts,
            hotkeys,
            recording,
            library: LibrarySettings::default(),
            preview: None,
            copies: None,
            has_pointer_come: true,
            exports: &[],
            recordings: None,
            actions: Vec::new(),
        }
    }

    /// What the clip menu's Re-encode makes: the recording settings each game runs on now.
    #[must_use]
    pub fn with_recordings(mut self, recordings: menu::Recordings<'a>) -> Self {
        self.recordings = Some(recordings);
        self
    }

    /// The export presets the clip menu's Export offers, in menu order.
    #[must_use]
    pub fn with_exports(mut self, presets: &'a [ExportPreset]) -> Self {
        self.exports = presets;
        self
    }

    #[must_use]
    pub fn with_library(mut self, library: LibrarySettings) -> Self {
        self.library = library;
        self
    }

    #[must_use]
    pub fn with_preview(mut self, preview: &'a mut dyn HoverPreview) -> Self {
        self.preview = Some(preview);
        self
    }

    #[must_use]
    pub fn with_copies(mut self, copies: &'a dyn Copies) -> Self {
        self.copies = Some(copies);
        self
    }

    /// Whether the user brought the pointer to where it stands (`hover::rest`); a view that is not
    /// told takes every pointer as the user's.
    #[must_use]
    pub fn with_pointer(mut self, has_come: bool) -> Self {
        self.has_pointer_come = has_come;
        self
    }
}

/// What the view keeps between frames.
#[derive(Default)]
pub(crate) struct ViewState {
    pub grid: grid::GridState,
    pub rest: hover::rest::Rest,
    pub overlay: hover::overlay::OverlayState,
    pub rail: rail::RailState,
    pub details: details::Details,
    pub filters: filters::State,
    pub confirming: Option<dialog::Confirming>,
    /// An add-on's entry waiting on the answer to its question.
    pub asking: Option<dialog::Asking>,
    /// The clip the user opened last: its tile carries the accent ring (with the viewer as the full
    /// view, the clip it showed last).
    pub opened: Option<ClipId>,
    /// The user's multi-selection (`select`).
    pub selection: Selection,
    pub collections: collections::State,
    /// The tag add of a selection while it is open (`tagging`).
    pub tagging: Option<select::tagging::Open>,
    /// The match history in the wall's place (`collections::history`).
    pub history: collections::history::State,
    /// How the user arranged the page ([`Panes`]).
    pub panes: Panes,
    /// The wall's choices as the last frame had them, for the head's View button (`head::look`), and what
    /// the user chose there since.
    library: LibrarySettings,
    looks: Vec<Action>,
}

/// One frame of the page: what the view reads, and the changes it hands back.
pub(crate) struct Page<'p> {
    pub model: &'p Model,
    pub derived: &'p mut Derived,
    pub filter: &'p mut Filter,
    pub history: &'p mut History,
    pub thumbs: &'p mut ThumbStore,
    pub state: &'p mut ViewState,
    /// The library's tags by use: the details panel's suggestions.
    pub tags: &'p TagIndex,
    pub clips_dir: &'p Path,
    pub today: Day,
    pub offset_minutes: i32,
    /// The user's changes this frame, for the page to issue.
    pub changes: Vec<(ClipId, Change)>,
    /// The clips of a delete of several confirmed this frame: the page reports them as one.
    pub batch: Vec<ClipId>,
    /// The user's collections and what each shows (`crate::shelf`).
    pub shelf: &'p mut Shelf,
    pub clock: &'p dyn Clock,
    /// The wall clock's now: a hand add notes it (`Collections::mark_used`).
    pub now: WallTime,
}

impl Page<'_> {
    /// The derived view again after the user changed the filter in this frame. The picked
    /// collection's clips come from the collections' index (`Derived::scope`); a collection that is
    /// gone is picked no longer.
    fn derive(&mut self) {
        let collections = self.shelf.collections();
        let is_known = |id: &CollectionId| collections.contains(*id);
        if !self.shelf.is_loading() && self.filter.collection.is_some_and(|id| !is_known(&id)) {
            self.filter.collection = None;
        }
        let picked = self.filter.collection.filter(is_known);
        let with_subs = picked.is_none_or(|id| self.state.collections.with_subs(id));
        let index = &self.shelf.index;
        let key = (index.version(), picked, with_subs);
        let members = || picked.map(|id| index.members(id, with_subs));
        self.derived.scope(key, members, || index.options(collections));
        let hold = self.state.grid.hold();
        self.derived.update(self.model, self.filter, (self.today, self.offset_minutes), hold);
    }

    /// The clips in the wall's order: sorted, filtered, searched.
    fn order(&self) -> Vec<ClipId> {
        let shown = self.model.shown();
        self.derived
            .order()
            .iter()
            .filter_map(|&index| shown.get(index))
            .map(|entry| entry.id)
            .collect()
    }
}

/// The wall's padding at the sides (`padding: 6px 20px 0`).
pub const PAGE_PADDING: f32 = ui_theme::theme::tokens::PAGE_PAD_LIBRARY;

/// A spacing token as an egui margin side.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spacing tokens are whole points far below 127"
)]
fn side(points: f32) -> i8 {
    points.round().clamp(0.0, 127.0) as i8
}

/// Draws the head's controls into `ui` (module doc, `head`).
pub(crate) fn show_head(ui: &mut Ui, page: &mut Page<'_>) {
    head::show(ui, page);
}

/// Whether the date rail stands at the right: the app's head keeps clear of it.
pub(crate) fn has_rail(state: &ViewState) -> bool {
    state.rail.is_shown()
}

/// The overlay's clip, where it stood and the moment its preview showed, last frame.
pub(crate) fn overlay(state: &ViewState) -> Option<(ClipId, Rect, Option<TimeSpan>)> {
    grid::preview_at(state)
}

/// Whether the details panel is open.
pub(crate) fn has_details(state: &ViewState) -> bool {
    state.details.is_open()
}

/// Opens or closes the details panel: the app keeps the user's choice across starts.
pub(crate) fn set_details(state: &mut ViewState, is_open: bool) {
    state.details.set_open(is_open);
}

/// Whether the collections rail is open, and the collections whose switch is off.
pub(crate) fn rail_state(state: &ViewState) -> (bool, Vec<CollectionId>) {
    (!state.collections.is_closed, state.collections.without_subs.clone())
}

/// The rail and the switches as the app kept them.
pub(crate) fn set_rail(state: &mut ViewState, is_open: bool, without_subs: Vec<CollectionId>) {
    state.collections.is_closed = !is_open;
    state.collections.without_subs = without_subs;
}

/// Draws what stands over another view: the quick add over the Viewer.
pub(crate) fn show_over(ui: &mut Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    collections::show_over(ui, page, view);
}

/// Draws the page into the rest of `ui`.
pub(crate) fn show(ui: &mut Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    let full = ui.available_rect_before_wrap();
    for look in std::mem::take(&mut page.state.looks) {
        match look {
            Action::TileSize(size) => view.library.tile_size = size,
            Action::MatchLine(on) => view.library.match_line = on,
            _ => {}
        }
        view.actions.push(look);
    }
    page.state.library = view.library;
    let copies = view.copies.filter(|_| view.library.groups == LibraryGroups::Match);
    let key = copies.map_or(u64::MAX, card::Copies::groups_key);
    page.derived.group(key, || copies.map(card::Copies::groups).unwrap_or_default());
    // The history has every match, however the wall stands.
    let key = view.copies.map_or(u64::MAX, card::Copies::groups_key);
    let told = || view.copies.map(|copies| (copies.history(), copies.groups()));
    page.history.take(key, || told().unwrap_or_default());
    if page.history.count() == 0 {
        // It does not come back by itself over the wall when the add-on does.
        page.state.history.set_open(false);
    }
    page.derive();
    if collections::history::is_open(page) {
        show_history(ui, full, page, view);
        return;
    }
    let order = page.order();
    page.state.selection.keep_shown(&order);
    select::keys(ui, page, &order);
    collections::keys(ui, page, view, &order);
    let details = page.state.details.is_open().then(|| page.state.panes.details_in(full.width()));
    let widths = (page.state.panes.rail, details.unwrap_or_default());
    let (rail, rest) = collections::split(full, &page.state.collections, widths);
    let (wall, panel) = details::split(rest, details);
    if let Some(rail) = rail {
        collections::show_rail(ui, rail, page, view);
    }
    let mut wall = wall;
    if page.filter.collection.is_some() {
        let (head, below) = wall.split_top_bottom_at_y(wall.top() + collections::HEAD_HEIGHT);
        collections::show_head(ui, head, page, view);
        wall = below;
    }
    let wall = filters::chips(ui, wall, page);
    let hovered = ui_widgets::within(ui, wall, |ui| grid::show(ui, page, view));
    if let Some(panel) = panel {
        details::show(ui, panel, page);
        page.state.panes.drag_details(ui, panel);
    }
    if let Some(rail) = rail {
        page.state.panes.drag_rail(ui, rail);
    }
    // Also when no tile shows, so a preview that played lets go.
    let rested = hovered.filter(|_| view.has_pointer_come);
    hover::rest::update(ui.ctx(), &mut page.state.rest, rested, view);
    dialog::show(ui, page, view);
    // Drawn behind another view (the Viewer), the page leaves its popovers to `show_over`.
    if ui.is_enabled() {
        collections::hand_over(ui.ctx(), page, view);
        collections::show_over(ui, page, view);
        select::tagging::show(ui, page);
    }
    ui.advance_cursor_after_rect(full);
}

/// The page while the match history stands in the wall's place: beside the rail, without what
/// belongs to clips.
fn show_history(ui: &mut Ui, full: Rect, page: &mut Page<'_>, view: &mut View<'_>) {
    page.state.selection.clear();
    page.state.rail.set_shown(false);
    page.state.overlay.close();
    page.state.grid.drawn.clear();
    collections::keys(ui, page, view, &[]);
    let (rail, rest) =
        collections::split(full, &page.state.collections, (page.state.panes.rail, 0.0));
    if let Some(rail) = rail {
        collections::show_rail(ui, rail, page, view);
    }
    collections::history::show(ui, rest, page, view);
    if let Some(rail) = rail {
        page.state.panes.drag_rail(ui, rail);
    }
    // A preview that played lets go.
    hover::rest::update(ui.ctx(), &mut page.state.rest, None, view);
    dialog::show(ui, page, view);
    if ui.is_enabled() {
        // What the rail's rows open.
        collections::show_over(ui, page, view);
    }
    ui.advance_cursor_after_rect(full);
}

/// Whether the rail stands closed or has no room: the head shows its button then.
pub(crate) fn rail_is_hidden(ui: &Ui, state: &ViewState) -> bool {
    let full = ui.ctx().content_rect();
    let details = state.details.is_open().then(|| state.panes.details_in(full.width()));
    let widths = (state.panes.rail, details.unwrap_or_default());
    state.collections.is_closed || !collections::has_room(full, widths)
}
