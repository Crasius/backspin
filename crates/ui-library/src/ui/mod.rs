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
//! - `grid`: the virtualised wall by day, its scroll anchor, the sticky day line and the
//!   skeleton; `layout` its geometry; `tile` one tile with its hover look and keys; `picture`
//!   the tile's picture (stored picture, its blurred stand-in, the veil of a clip that cannot
//!   play); `grid::tile_size` the tile size the wall's Ctrl+wheel and keys step; `hover` the rest
//!   that tells a look from a fly-over and the overlay that plays the cut; `grid::rail` the date
//!   rail, its bubble and Back to today; `menu` the clip menu.
//! - `details`: the details panel at the right (name, tags, favourite, details, Previous and
//!   Next).
//! - `grid::states`: the empty library, no favourites and no match, each with its way on (the filter
//!   to drop, in one click);
//!   `dialog`: the delete confirmation, of one clip or of the selection.
//! - `card`: where a card's clip is (its mark), what the add-ons offer for it ([`Copies`]), and
//!   what the user asked of a card.
//! - `select`: the multi-selection's keys (Ctrl+A, Escape) and the selection bar the head shows
//!   while any clip is selected; a selected clip's menu and keys act on the selection (`menu`).
//! - `added`: what add-ons put on the page; `areas` the page as places they can stand in, beside,
//!   around or instead of what is there.
//! - `drag_out`: the drag of tiles, and its way out of the window as files.
//!
//! Keyboard: Tab and the arrow keys move between the head's controls and the tiles, a tile being
//! one stop. The filter's popover has its own keys (`filters::popover`). On a tile Enter plays, I
//! opens the details, F2 renames, F stars, Ctrl+C copies the file, X opens its menu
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

mod added;
mod areas;
mod card;
mod details;
mod dialog;
mod drag_out;
mod filters;
mod grid;
mod head;
mod hover;
pub mod layout;
mod menu;
mod picture;
mod select;
mod tile;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::view::Shows;
use bsp_model::clip::preview::PreviewPiece;
use bsp_model::ids::ClipId;
use bsp_model::settings::{
    ExportPreset, HotkeySettings, LibrarySettings, PresetId, RecordingSettings, Template, TileSize,
};
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use egui::{Id, Rect, Ui};
use ui_base::runtime::Background;
use ui_theme::toasts::Toasts;
use ui_view::places::Taken;
use ui_view::{Painter, Pictures, Places};

use crate::logic::derived::Derived;
use crate::logic::filter::Filter;
use crate::logic::selection::Selection;
use crate::logic::words::Day;
use crate::logic::{Change, Model};
use crate::thumbs::ThumbStore;

pub use self::added::Choices;
pub use self::areas::widths::Widths;
pub use self::card::{Copies, DELETE_REMOTE, Live, Offer, Storage, Upload, icon_of as upload_icon};
pub use self::grid::DrawnCard;
pub(crate) use self::grid::Hand;
pub use self::grid::rail::RailDrawn;
pub use self::head::HEAD_DRAG_ROOM;
pub use self::hover::overlay::CORNERS as HOVER_CORNERS;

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
    /// The delete dialog's "also there": once the copy is deleted, the app deletes the clip
    /// here too ([`crate::Library::delete_here`]), as the user saw it when they were asked.
    pub then_delete: Option<Arc<ClipEntry>>,
    /// The job it stops ([`Offer::job`]).
    pub job: Option<u64>,
}

impl AddonAsk {
    pub fn of(clip: ClipId, offer: &Offer) -> Self {
        let Offer { addon, action, job, .. } = offer.clone();
        Self { clip, addon, action, then_delete: None, job }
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
    /// Something an add-on opened stands over the page and takes the keys first.
    pub is_covered: bool,
    /// Pictures of clips off screen may be made now: nothing plays, on this page or in a game.
    pub may_fill: bool,
    /// The export presets in menu order: the clip menu's Export; none without them.
    pub exports: &'a [ExportPreset],
    /// The recording settings a game runs on now: the clip menu's Re-encode; without them Re-encode
    /// is not offered.
    pub recordings: Option<menu::Recordings<'a>>,
    /// What draws what add-ons add to the page; a page without it is the plain library.
    pub painter: Option<Painter<'a>>,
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
            is_covered: false,
            may_fill: true,
            exports: &[],
            recordings: None,
            painter: None,
            actions: Vec::new(),
        }
    }

    /// What the clip menu's Re-encode makes: the recording settings each game runs on now.
    #[must_use]
    pub fn with_recordings(mut self, recordings: menu::Recordings<'a>) -> Self {
        self.recordings = Some(recordings);
        self
    }

    /// What add-ons add to the page.
    #[must_use]
    pub fn with_painter(mut self, painter: Painter<'a>) -> Self {
        self.painter = Some(painter);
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

    /// Whether pictures of clips off screen may be made now ([`Self::may_fill`]).
    #[must_use]
    pub fn with_fill(mut self, may_fill: bool) -> Self {
        self.may_fill = may_fill;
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

impl View<'_> {
    fn pictures(&mut self) -> Option<&mut dyn Pictures> {
        Some(&mut *self.painter.as_mut()?.pictures)
    }

    /// Whether what add-ons have in `area` by a place of their own stands among the others there
    /// ([`Painter::has_moved`]).
    fn has_moved(&self, area: &str) -> bool {
        self.painter.as_ref().is_some_and(|painter| painter.has_moved(area))
    }

    /// The same view with `painter`, which is somewhere inside a view of an add-on. It has the
    /// actions until they are taken back.
    fn lent<'s>(&'s mut self, painter: &'s mut Painter<'_>) -> View<'s> {
        let preview = self.preview.as_mut();
        View {
            background: self.background,
            toasts: &mut *self.toasts,
            hotkeys: self.hotkeys,
            recording: self.recording,
            library: self.library,
            preview: preview.map(|preview| &mut **preview as &mut dyn HoverPreview),
            copies: self.copies,
            has_pointer_come: self.has_pointer_come,
            is_covered: self.is_covered,
            may_fill: self.may_fill,
            exports: self.exports,
            recordings: self.recordings,
            painter: Some(painter.borrowed()),
            actions: std::mem::take(&mut self.actions),
        }
    }
}

/// What the view keeps between frames.
#[derive(Default)]
pub(crate) struct ViewState {
    pub grid: grid::GridState,
    pub rest: hover::rest::Rest,
    pub overlay: hover::overlay::OverlayState,
    pub rail: grid::rail::RailState,
    pub details: details::Details,
    /// How wide the user made the rail and the details; the app keeps it.
    pub widths: Widths,
    pub filters: filters::State,
    pub confirming: Option<dialog::Confirming>,
    /// The clip the user opened last: its tile carries the accent ring (with the viewer as the full
    /// view, the clip it showed last).
    pub opened: Option<ClipId>,
    /// The user's multi-selection (`select`), the order of the wall it was last held against, and
    /// what the frame reads of it.
    pub selection: Selection,
    pub held_against: u64,
    pub(in crate::ui) picked: Option<Rc<card::answer::Picked>>,
    /// What add-ons put on the page, and the areas some of them stand in.
    pub added: added::State,
    pub areas: areas::Drawn,
    /// [`View::is_covered`] last frame, for the head, which is drawn before the page.
    pub is_covered: bool,
}

/// One frame of the page: what the view reads, and the changes it hands back.
pub(crate) struct Page<'p> {
    /// `View::is_covered`.
    pub is_covered: bool,
    pub model: &'p Model,
    pub derived: &'p mut Derived,
    pub filter: &'p mut Filter,
    pub thumbs: &'p mut ThumbStore,
    pub state: &'p mut ViewState,
    pub clips_dir: &'p Path,
    pub today: Day,
    pub offset_minutes: i32,
    /// The user's changes this frame, for the page to issue.
    pub changes: Vec<(ClipId, Change)>,
    /// The clips of a delete of several confirmed this frame: the page reports them as one.
    pub batch: Vec<ClipId>,
    /// The add-ons' places while the page itself is drawn ([`View::painter`]), and who stands in its
    /// areas.
    pub places: Option<&'p Places>,
    pub taken: Taken,
    /// Where the user's hand is on the wall this frame, and the tile the pointer is on.
    pub hand: Hand,
    pub hovered: Option<ClipId>,
    /// The wall was drawn in this frame.
    pub has_wall: bool,
    /// The clips add-ons drew their own way in this frame (`card::rows`), and how they stand in each
    /// view.
    pub rows: Vec<card::rows::Drawn>,
    pub lines: Vec<(Id, ui_view::Order)>,
}

impl<'p> Page<'p> {
    /// The page with what add-ons put into it.
    pub fn with_places(self, places: Option<&'p Places>) -> Self {
        let taken = places.map_or_default(|places| places.taken(areas::LIBRARY));
        Self { places, taken, ..self }
    }
}

impl Page<'_> {
    /// The derived view again after the user changed the filter in this frame. The clips of an
    /// add-on's line come from its list; a line that is gone is picked no longer
    /// (`added::scope::take`).
    fn derive(&mut self) {
        added::scope::take(self);
        let hold = self.state.grid.hold(self.hand, self.derived.has_groups());
        self.derived.update(self.model, self.filter, (self.today, self.offset_minutes), hold);
    }

    /// The clips in the wall's order: sorted, filtered, searched.
    fn order(&self) -> Rc<[ClipId]> {
        self.derived.clips().clone()
    }

    /// Lets go of the selected clips the wall does not show any more, once for each new order.
    fn keep_selection(&mut self) {
        let arranged = self.derived.arranged();
        if self.state.selection.is_empty() || self.state.held_against != arranged {
            self.state.selection.keep_shown(|clip| self.derived.place(clip).is_some());
            self.state.held_against = arranged;
        }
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
pub(crate) fn show_head(ui: &mut Ui, page: &mut Page<'_>, painter: Option<Painter<'_>>) {
    page.is_covered = page.state.is_covered;
    added::keys::take(ui, page, ui_view::KeyTurn::First);
    head::show(ui, page, painter);
}

/// The app shows another page: what add-ons have open in the areas of this one is closed.
pub(crate) fn left(state: &mut ViewState, places: &Places) {
    areas::left(&mut state.areas, places);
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

/// Opens the details panel on `entry`.
pub(crate) fn open_details(state: &mut ViewState, entry: &ClipEntry) {
    state.details.open_on(entry, details::Focus::None);
}

/// Opens or closes the details panel: the app keeps the user's choice across starts.
pub(crate) fn set_details(state: &mut ViewState, is_open: bool) {
    state.details.set_open(is_open);
}

/// Puts the clips `addon` names in `shows` alone on the wall.
pub(crate) fn show_of(page: &mut Page<'_>, addon: &str, shows: &Shows) {
    added::scope::show_on_wall(page, addon, shows);
}

/// Draws the page into the rest of `ui`.
pub(crate) fn show(ui: &mut Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    let full = ui.available_rect_before_wrap();
    page.hand = page.state.grid.hand(ui.ctx(), view.has_pointer_come);
    page.is_covered = view.is_covered;
    page.state.is_covered = view.is_covered;
    added::walls::take(page);
    page.derive();
    page.keep_selection();
    areas::begin(ui, (page, view), full);
    select::keys(ui, page, &page.order());
    let rail = page.state.widths.rail_in(full.width(), page.state.details.is_open());
    added::rail::keys(ui, page, view, rail);
    added::keys::take(ui, page, ui_view::KeyTurn::Last);
    areas::show(ui, (page, view), areas::LIBRARY, full);
    if !page.has_wall {
        grid::is_gone(page);
    }
    card::rows::answer(ui, page, view);
    // Also when no tile shows, so a preview that played lets go.
    let rested = page.hovered.filter(|_| view.has_pointer_come);
    hover::rest::update(ui.ctx(), &mut page.state.rest, rested, view);
    dialog::show(ui, page, view);
    if ui.is_enabled() {
        drag_out::hand_over(ui.ctx(), page, view);
        drag_out::badge(ui);
    }
    areas::end(page);
    ui.advance_cursor_after_rect(full);
}

/// Whether add-ons have sections for a rail that stands closed or has no room: the head shows its
/// button then.
pub(crate) fn rail_is_hidden(ui: &Ui, state: &ViewState) -> bool {
    let full = ui.ctx().content_rect();
    let has_room = state.widths.has_room(full.width(), state.details.is_open());
    let added = &state.added;
    // Who has the page their own way puts the rail somewhere, or not at all.
    added.has_rail() && !added.is_replaced && (added.is_rail_closed || !has_room)
}
