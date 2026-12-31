//! The overlay editor page (one canvas, its stages as tabs): what lies over the clips of all games or of
//! one game, the layers of add-ons and the user's own pictures, edited the way a clip's are in the editor
//! (`ui_overlay`: one implementation for both).
//!
//! - **The row** ("Overlay editor") has one button, "Open"; the table keeps no slider of the
//!   overlay (less is more).
//! - **The page** takes the whole content area in place of the page it opened from (placement needs
//!   a big stage, not a small dialog). Its head is the app's page head, one line: the way back,
//!   named after that page; "Overlay for" with the scope list (All games and every game of the
//!   gallery), which switches whose overlay is edited without leaving the page; the line that says
//!   whether a game follows All games or has its own look, with "Reset" (`ui_overlay::whose`); Undo
//!   and Redo at the right. Under it three cards: the picture takes all the room left of the
//!   inspector and above the tray; the tray under it is the stage switch and what the stage works
//!   on (`ui_overlay::tray`: Layout, Keys, Background); the inspector at the right holds the list of all
//!   that lies over the picture, the clip's own list too (`ui_overlay::list`), and under it the selected
//!   part's rows (`ui_overlay::panel`). Inside a layer's pieces the list is away.
//! - **The parts** are the layers add-ons draw over the clips of the edited scope
//!   (`crate::page::SettingsPage::layers`) and the pictures of its look. Without a layer and a kind of picture
//!   to add there is no row and no page.
//! - **From a clip** the page opens on the part picked there ([`open_overlay`]), and its way back leads to
//!   that clip again ([`Action::BackToClip`]).
//! - **A picture's file** goes to the one place many clips read it from (`bsp_store::library::films::shelf`).
//!   One that no look names any more stays while this page or a clip is open, whose Undo may bring it back
//!   ([`pictures::tidy_pictures`]).
//! - **The picture** is the canvas (`ui_overlay::canvas`). Behind the parts stands the scope's
//!   backdrop ([`super::backdrop`]), chosen in the Background stage. On the picture the layers draw
//!   the demo track (`ui_overlay::demo`) in a loop, so the mouse pad's trail moves and the
//!   keyboard's caps go down while the user moves them.
//! - **Whose overlay.** A game follows All games until the first change on its page makes the
//!   look its own; the head's line turns to "Own look" at that moment, and its "Reset" makes the
//!   game follow again (as the row "Own look for this game" does). A clip with a look of its own
//!   keeps it; every other clip shows the change, in an open editor too (the app hands the editor
//!   the page's settings each frame).
//! - **One saving rule**: every change applies at once and is saved when no pointer button is down,
//!   so a drag or a slider's pull saves once when it ends; the backdrop's choice too. Nothing waits
//!   for a Done. Ctrl+Z and Ctrl+Y (and the head's Undo and Redo) take a change back and do it
//!   again (`ui_overlay::history`, one list per scope visit). Escape goes one step back and never
//!   discards: an open clip list, the shortcut sheet or a drag first, then from Keys or Background
//!   to Layout, then Fit, then it leaves the page; the way back, the app's Back (Alt+Left, Mouse 4:
//!   `SettingsPage::back`) and another page in the sidebar leave it too.
//! - **Cost.** The demo track is made when the page opens and dropped when it closes. The loop
//!   asks for frames only while the page shows and motion is on; under reduced motion the
//!   picture holds one moment and asks for none.

pub(crate) mod cards;
pub(crate) mod head;
pub(crate) mod pictures;

use bsp_i18n::{Text, t, text};
use bsp_model::clip::InputOverlay;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::OverlaySettings;
use bsp_model::time::TimeSpan;
use egui::{Id, Key, Rect, TextureHandle, Ui, UiBuilder, Vec2, pos2, vec2};
use ui_overlay::adding::Adding;
use ui_overlay::demo::Demo;
use ui_overlay::history::History;
use ui_overlay::layers::Layers;
use ui_overlay::stills::Stills;
use ui_overlay::{Ctx, Editing, Part, Target, film, tray};
use ui_theme::surfaces;
use ui_theme::theme::motion;
use ui_theme::theme::tokens;
use ui_view::{Painter, Places};
use ui_widgets::layout::panel;

use crate::logic::backdrop::{self, Backdrops, Shown};
use crate::logic::fields::Field;
use crate::page::{Action, Page, SettingsPage};
use crate::save::When;
use crate::ui::about::activity::Dialog;
use crate::ui::bind::backdrop::{ClipList, Loader, picker, sources};
use crate::ui::{PAD_SIDE, PAD_TOP, controls, table};

/// The row's button and its name for screen readers.
pub(crate) const OPEN: Text = text!("button.open");
pub(crate) const EDIT: Text = text!("overlay.edit");
/// The picture, as screen readers name it.
pub(crate) const PICTURE: Text = text!("overlay.picture");
/// What one undo step keeps: the overlays and the backdrops (module doc, One saving rule).
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    overlay: OverlaySettings,
    backdrops: Backdrops,
}

/// Where the way back leads.
#[derive(Clone, Debug, Default)]
enum WayBack {
    #[default]
    Search,
    Page(Page),
    /// A game's page, by the game's name.
    Game(String),
    /// The clip whose inspector opened the page.
    Clip,
}

impl WayBack {
    fn words(&self) -> &str {
        match self {
            Self::Search => t!("overlay.search"),
            Self::Page(page) => page.label(),
            Self::Game(name) => name,
            Self::Clip => t!("overlay.back_clip"),
        }
    }
}

/// The page between frames (module doc).
#[derive(Default)]
pub(crate) struct Board {
    state: Dialog,
    /// The page it opened from, set on its first frame: another page in the sidebar leaves it.
    from: Option<Page>,
    /// The game page under it when it opened, which the way back shows again.
    under: Option<GameId>,
    /// Where the way back leads, set on its first frame.
    back: WayBack,
    /// The scope list: `None` for all games, then each game of the gallery with its name.
    scopes: Vec<(Option<GameId>, String)>,
    /// The games that do not follow the look of all games, as the head names them.
    keep: head::Keep,
    /// The game whose overlay the page edits; `None` edits the default for all games.
    game: Option<GameId>,
    edit: Editing<OverlaySettings>,
    history: History<Kept>,
    /// What the demo track holds while the page shows.
    demo: Option<Demo>,
    /// The input time of the page's first frame: the loop's start.
    opened: Option<f64>,
    /// A change waits for the pointer to come up before it saves.
    is_unsaved: bool,
    sliders: Vec<Id>,
    /// The clip list over the picture while it is open.
    list: Option<ClipList>,
    /// The strip's playhead while a pointer scrubs it: written when the pointer comes up.
    scrub: Option<(ClipId, TimeSpan)>,
    /// A clip was picked this frame: the strip takes the focus.
    is_strip_new: bool,
    /// The pictures of the looks shown, and the one on its way into the look of a game or of all games.
    stills: Stills<TextureHandle>,
    adding: Adding<Option<GameId>>,
}

impl Board {
    /// Opens for `game`'s overlay, the first of `layers` selected.
    fn open(&mut self, game: Option<GameId>, layers: &Layers) {
        *self = Self { state: Dialog::Opening, game, demo: Demo::new(), ..Self::default() };
        if let Some(first) = layers.iter().next() {
            self.edit.select(first.part);
        }
    }

    /// Whether its way back leads to a clip.
    pub(crate) fn is_from_clip(&self) -> bool {
        matches!(self.back, WayBack::Clip)
    }

    /// Whether the page is open or opens on its next frame.
    pub(crate) fn is_open(&self) -> bool {
        self.state != Dialog::Closed
    }

    /// The layer `part` on the picture as the last frame drew it; for the walkthroughs.
    #[cfg(test)]
    pub(crate) fn layer_shown(&self, part: ui_overlay::Part) -> ui_overlay::drawn::LayerShown {
        self.edit.shown(part)
    }

    /// The zoom over Fit the picture rests at or moves to; for the walkthroughs.
    #[cfg(test)]
    pub(crate) fn zoom(&self) -> f32 {
        self.edit.canvas.zoom()
    }

    /// The stage shown; for the walkthroughs.
    #[cfg(test)]
    pub(crate) fn stage(&self) -> ui_overlay::canvas::Stage {
        self.edit.stage()
    }

    /// The game whose overlay the page edits; for the walkthroughs.
    #[cfg(test)]
    pub(crate) fn game(&self) -> Option<&GameId> {
        self.game.as_ref()
    }

    /// Whether the clip list is open; for the walkthroughs.
    #[cfg(test)]
    pub(crate) fn is_list_open(&self) -> bool {
        self.list.is_some()
    }
}

/// The overlay the page edits: the game's on its page, else the default for all games.
struct Scope<'a> {
    overlay: &'a mut OverlaySettings,
    game: Option<&'a GameId>,
}

impl Target for Scope<'_> {
    type Before = OverlaySettings;

    fn overlay(&self) -> &InputOverlay {
        self.game.map_or(&self.overlay.defaults, |game| self.overlay.for_game(game))
    }

    fn set(&mut self, overlay: InputOverlay) {
        match self.game {
            Some(game) => self.overlay.set_for_game(game, overlay),
            None => self.overlay.set_for_all(overlay),
        }
    }

    fn before(&self) -> OverlaySettings {
        self.overlay.clone()
    }

    fn restore(&mut self, before: OverlaySettings) {
        *self.overlay = before;
    }
}

/// Follows what the add-ons that are on draw over the clips of the scope the page shows: the open
/// overlay page's, a game's page's, or all games'.
pub(crate) fn follow(page: &mut SettingsPage, which: Page, query: &str, places: &Places) {
    let is_game = which == Page::Games && table::normalized(query).is_none();
    let game = if page.view.overlay.is_open() {
        page.view.overlay.game.as_ref()
    } else {
        page.view.game.as_ref().filter(|_| is_game)
    };
    page.layers.follow(places, game.map(GameId::as_str), true);
}

/// Opens the page on `part` of what lies over the clips of `game`, or of all games, from the inspector of a clip
/// (module doc, From a clip); the page the shell shows for it.
pub fn open_overlay(page: &mut SettingsPage, game: Option<GameId>, part: Part) -> Page {
    let board = &mut page.view.overlay;
    board.open(game, &Layers::default());
    board.back = WayBack::Clip;
    board.edit.select(part);
    Page::Recording
}

/// The row's control (module doc, The row).
pub(crate) fn row(ui: &mut Ui, page: &mut SettingsPage) -> Option<When> {
    if controls::button(ui, OPEN.get(), EDIT.get()) {
        let game = page.scope().cloned();
        if let Some(game) = &game {
            page.art.forget_still(game);
        }
        page.view.overlay.open(game, &page.layers);
    }
    // The page saves what it changes.
    None
}

/// Draws the page into `ui`'s room while it is open (module doc); whether it did. `which` is
/// the sidebar's page and `query` the search's words: the page it opened from, and the game
/// page under it.
pub(crate) fn show(
    ui: &mut Ui,
    page: &mut SettingsPage,
    (which, query): (Page, &str),
    painter: &mut Painter<'_>,
    now: f64,
) -> bool {
    let board = &mut page.view.overlay;
    if board.state == Dialog::Closed {
        return false;
    }
    if board.state == Dialog::Opening {
        first_frame(page, (which, query));
    }
    let board = &page.view.overlay;
    let under = if which == Page::Games { page.view.game.as_ref() } else { None };
    let is_left = board.from != Some(which) || board.under.as_ref() != under;
    if is_left || !has_parts(&page.layers) {
        page.view.overlay = Board::default();
        page.backdrop.clear();
        return false;
    }
    let game = board.game.clone();
    let still = game.as_ref().and_then(|game| page.art.still(ui.ctx(), game));
    let is_closed = match &game {
        Some(game) => {
            page.show_game(game);
            page.in_game(|page| draw(ui, page, still.as_ref(), painter, now))
        }
        None => draw(ui, page, None, painter, now),
    };
    if is_closed {
        close(page);
    } else {
        page.view.overlay.state = Dialog::Open;
    }
    true
}

/// Leaves the page by its way back.
pub(crate) fn close(page: &mut SettingsPage) {
    if page.view.overlay.is_from_clip() {
        page.request(Action::BackToClip);
    }
    page.view.overlay = Board::default();
    page.backdrop.clear();
}

/// Whether there is something to lie over a clip (module doc, The parts).
pub(crate) fn has_parts(layers: &Layers) -> bool {
    !layers.is_empty() || !layers.films().is_empty()
}

/// What the page keeps from where it opened: the page and game under it, the way back's words
/// and the scope list.
fn first_frame(page: &mut SettingsPage, (which, query): (Page, &str)) {
    let under = if which == Page::Games { page.view.game.clone() } else { None };
    let name_of = |game: &GameId| page.texts.name(game).to_owned();
    let back = match &under {
        _ if page.view.overlay.is_from_clip() => WayBack::Clip,
        Some(game) => WayBack::Game(name_of(game)),
        None if table::normalized(query).is_some() => WayBack::Search,
        None => WayBack::Page(which),
    };
    let mut scopes = vec![(None, String::new())];
    scopes.extend(
        page.texts.tiles.iter().map(|tile| (Some(tile.game.id.clone()), tile.game.name.clone())),
    );
    if let Some(game) = &page.view.overlay.game
        && !scopes.iter().any(|(scope, _)| scope.as_ref() == Some(game))
    {
        scopes.push((Some(game.clone()), name_of(game)));
    }
    let board = &mut page.view.overlay;
    board.from = Some(which);
    board.under = under;
    board.back = back;
    board.scopes = scopes;
}

/// What the user asked of the head, or by its keys, this frame: one thing at most, as one click or
/// one key press asks one.
#[derive(Clone, Debug, PartialEq)]
enum Asked {
    Back,
    /// Another scope from the list (`None`: all games).
    Scope(Option<GameId>),
    Reset,
    Undo,
    Redo,
}

/// The page; true when the user left it.
fn draw(
    ui: &mut Ui,
    page: &mut SettingsPage,
    still: Option<&TextureHandle>,
    painter: &mut Painter<'_>,
    now: f64,
) -> bool {
    let egui_ctx = ui.ctx().clone();
    let is_new = page.view.overlay.state == Dialog::Opening;
    let is_moving = motion::is_on(&egui_ctx);
    let is_held = ui.input(|input| input.pointer.any_down());
    let start =
        Kept { overlay: page.draft.overlay.clone(), backdrops: page.backdrop.chosen.clone() };
    // The keys this page records: the key picker marks the others.
    let recorded = page.recording().input_keys;
    let offset_minutes = page.utc_offset_minutes;
    page.backdrop.take(&egui_ctx);
    pictures::follow(page, &egui_ctx);

    // The app's page head over the cards (module doc, The page).
    let room = ui.available_rect_before_wrap();
    let band = Rect::from_min_size(room.min, vec2(room.width(), tokens::HEADER_HEIGHT));
    let head_rect = panel::page_head_in(ui, band, |ui| ui.max_rect());
    let body = Rect::from_min_max(pos2(room.left(), band.bottom()), room.max);
    let inner = body.shrink2(vec2(f32::from(PAD_SIDE), f32::from(PAD_TOP)));
    let mut ui = ui.new_child(UiBuilder::new().id_salt("ui-settings overlay page").max_rect(room));
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    page.view.overlay.keep.follow(&page.draft.overlay, &page.texts);
    let asked = head::show(&mut ui, page, head_rect, is_new).or_else(|| undo_keys(&ui));
    // An open menu takes Escape first: the head's scope list consumes it as it draws, and one of the
    // board draws after this (module doc, One saving rule). The clip list closes here.
    let board = &mut page.view.overlay;
    let escapes = ui.input(|input| input.key_pressed(Key::Escape))
        && (board.list.is_some() || !surfaces::popup_is_open(&egui_ctx));
    let game = board.game.clone();
    if asked == Some(Asked::Reset) {
        match &game {
            Some(game) => page.draft.overlay.reset_game(game),
            None => page.draft.overlay.set_for_all(InputOverlay::default()),
        }
    }
    let closes_list = escapes && board.list.take().is_some();
    let ground = behind(&egui_ctx, &mut page.backdrop, (board.scrub, game.as_ref()), still);
    let mut scope = Scope { overlay: &mut page.draft.overlay, game: game.as_ref() };
    let is_given_up = closes_list || (escapes && ui_overlay::escape(&mut board.edit, &mut scope));
    let cards = cards::layout(inner, board.edit.stage());

    let seconds = now - *board.opened.get_or_insert(now);
    let moment = Demo::moment(seconds, !is_moving);
    board.sliders.clear();
    let mut ctx = Ctx {
        target: scope,
        edit: &mut board.edit,
        layers: &page.layers,
        source: board.demo.as_ref().map(|demo| demo.source(painter.places, moment)),
        plays: None,
        films: film::Shown { at: None, screens: &mut board.stills },
        pictures: &mut *painter.pictures,
        sliders: &mut board.sliders,
        now,
        recorded: Some(recorded),
    };
    cards::picture(&mut ui, &mut ctx, cards.picture, ground.texture.as_ref());
    if let Some(body) = tray::show(&mut ui, &mut ctx, cards.tray, true) {
        let room = sources::Room {
            loader: &mut page.backdrop,
            list: &mut board.list,
            scrub: &mut board.scrub,
            is_strip_new: &mut board.is_strip_new,
            game: game.as_ref(),
        };
        sources::show(&mut ui, room, body, is_held);
    }
    if let Some(wants) = cards::inspector(&mut ui, &mut ctx, &board.adding, cards.inspector) {
        board.adding.ask((wants, game.clone()), (page.pick_picture)(&egui_ctx));
    }
    clip_list(&egui_ctx, page, (cards.picture, ground.clip), offset_minutes);
    page.backdrop.dispatch(&egui_ctx);

    walk_history(page, &start, is_held, asked.as_ref());
    if let Some(Asked::Scope(to)) = &asked {
        switch(page, to.clone());
    }
    let close = asked == Some(Asked::Back) || (escapes && !is_given_up);
    let board = &mut page.view.overlay;
    board.is_unsaved |= page.draft.overlay != start.overlay;
    if board.is_unsaved && !is_held {
        board.is_unsaved = false;
        page.commit(Field::Overlay, When::Now, now);
    }
    if is_moving && !close {
        // The demo loop (module doc, Cost).
        egui_ctx.request_repaint();
    }
    close
}

/// Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z while no field has the keys; a field keeps its own undo.
fn undo_keys(ui: &Ui) -> Option<Asked> {
    if ui_theme::keys::is_typing(ui.ctx()) {
        return None;
    }
    ui.input_mut(|input| {
        // Ctrl+Shift+Z first: Ctrl+Z alone would take it too.
        if input.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::Z)
            || input.consume_key(egui::Modifiers::COMMAND, Key::Y)
        {
            Some(Asked::Redo)
        } else {
            input.consume_key(egui::Modifiers::COMMAND, Key::Z).then_some(Asked::Undo)
        }
    })
}

/// The clip list over the picture while it is open (`picture`, and the clip the picture shows):
/// a picked clip is the background at once, a third into it or at its kept frame.
fn clip_list(
    egui_ctx: &egui::Context,
    page: &mut SettingsPage,
    shown: (Rect, Option<ClipId>),
    offset_minutes: i32,
) {
    let board = &mut page.view.overlay;
    let Some(list) = &mut board.list else { return };
    let game = board.game.as_ref();
    let loader = &mut page.backdrop;
    let words = (offset_minutes, game.map(|game| name(&board.scopes, game)));
    match picker::show(egui_ctx, loader, &mut list.filter, (shown.0, shown.1, list.anchor), words) {
        picker::Picked::Nothing => {}
        picker::Picked::Close => board.list = None,
        picker::Picked::Clip(id) => {
            if let Some(clip) = loader.clip(id) {
                let at = backdrop::opening(clip, loader.chosen.get(game));
                loader.chosen.set(game, backdrop::Choice::Frame { clip: id, at });
                board.is_strip_new = true;
            }
            board.list = None;
        }
    }
}

/// Closes the frame's step once the pointer is up, then takes one back or does it again when
/// asked (module doc, One saving rule).
fn walk_history(page: &mut SettingsPage, start: &Kept, is_held: bool, asked: Option<&Asked>) {
    let history = &mut page.view.overlay.history;
    let now = Kept { overlay: page.draft.overlay.clone(), backdrops: page.backdrop.chosen.clone() };
    history.track(start, &now, is_held);
    let step = match asked {
        _ if is_held => None,
        Some(Asked::Undo) => history.undo(now),
        Some(Asked::Redo) => history.redo(now),
        _ => None,
    };
    if let Some(step) = step {
        page.draft.overlay = step.overlay;
        page.backdrop.chosen = step.backdrops;
    }
}

/// The name of `game` in the scope list.
fn name<'a>(scopes: &'a [(Option<GameId>, String)], game: &'a GameId) -> &'a str {
    scopes
        .iter()
        .find(|(scope, _)| scope.as_ref() == Some(game))
        .map_or(game.as_str(), |(_, name)| name.as_str())
}

/// Shows the overlay of `to` (`None`: all games) on the same page (module doc, The page): the
/// stage and the selected part stay; the undo list starts again, as its steps were another
/// overlay's.
fn switch(page: &mut SettingsPage, to: Option<GameId>) {
    if let Some(game) = &to {
        page.art.forget_still(game);
    }
    let board = &mut page.view.overlay;
    board.game = to;
    board.history = History::default();
    board.list = None;
    board.scrub = None;
}

/// What stands behind the parts this frame and the clip it is a frame of.
struct Behind {
    /// The still; `None` is the sample scene.
    texture: Option<TextureHandle>,
    clip: Option<ClipId>,
}

/// The backdrop of `game`'s scope (`crate::logic::backdrop::resolve`), or the frame at the
/// strip's playhead while a pointer scrubs it; `still` is the game's newest still.
fn behind(
    ctx: &egui::Context,
    loader: &mut Loader,
    (scrub, game): (Option<(ClipId, TimeSpan)>, Option<&GameId>),
    still: Option<&TextureHandle>,
) -> Behind {
    let scrubbed = scrub.and_then(|(clip, at)| {
        let index = loader.clips.iter().position(|known| known.id == clip)?;
        Some(Shown::Frame { clip: index, at })
    });
    let shown =
        scrubbed.unwrap_or_else(|| backdrop::resolve(&loader.clips, game, loader.chosen.get(game)));
    match shown {
        // A game whose newest clip has no picture shows the sample scene.
        Shown::Newest if still.is_some() => Behind { texture: still.cloned(), clip: None },
        Shown::Scene | Shown::Newest => Behind { texture: None, clip: None },
        Shown::Frame { clip, at } => {
            let clip = loader.clips[clip].clone();
            let texture = loader.frame(ctx, (&clip, at));
            Behind { texture, clip: Some(clip.id) }
        }
    }
}
