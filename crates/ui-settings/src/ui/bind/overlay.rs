//! The overlay editor page (one canvas, its stages as tabs): the input overlay's places, sizes,
//! looks and own caps for all games or for one game, edited the way a clip's are in the editor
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
//!   on (`ui_overlay::tray`: Layout, Keys, Background); the inspector at the right holds the
//!   selected part's rows (`ui_overlay::panel`).
//! - **The parts** are the layers add-ons draw over the clips of the edited scope
//!   (`crate::page::SettingsPage::layers`). Without one there is no row and no page.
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

use bsp_i18n::{Text, t, text};
use bsp_model::clip::InputOverlay;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::OverlaySettings;
use bsp_model::time::TimeSpan;
use egui::{
    Align, Id, Key, Layout, Rect, ScrollArea, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder,
    Vec2, pos2, vec2,
};
use ui_overlay::canvas::{Frame, Ground};
use ui_overlay::demo::Demo;
use ui_overlay::history::History;
use ui_overlay::layers::Layers;
use ui_overlay::whose::{self, Line};
use ui_overlay::{Ctx, Editing, Target};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, motion};
use ui_view::{Painter, Places};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::dropdown;
use ui_widgets::layout::panel;

use super::regions::fitted;
use crate::logic::backdrop::{self, Backdrops, Shown};
use crate::logic::fields::Field;
use crate::page::{Page, SettingsPage};
use crate::save::When;
use crate::ui::about::activity::Dialog;
use crate::ui::bind::backdrop::{ClipList, Loader, picker, sources};
use crate::ui::{PAD_SIDE, PAD_TOP, controls, table};

/// The inspector card's width and padding and the gap between the cards.
const INSPECTOR: f32 = tokens::POPOVER_WIDTH;
const CARD_PAD: f32 = ui_overlay::panel::PAD;
const BETWEEN: f32 = tokens::SPACE_L;
/// The tray's share of the body's height, held between its least and its most (ours).
const TRAY_SHARE: f32 = 0.26;
/// The row's button and its name for screen readers.
pub(crate) const OPEN: Text = text!("button.open");
pub(crate) const EDIT: Text = text!("overlay.edit");
/// The picture, as screen readers name it.
pub(crate) const PICTURE: Text = text!("overlay.picture");
/// The head's words (module doc, The page).
pub(crate) const OVERLAY_FOR: Text = text!("overlay.for");
pub(crate) const ALL_GAMES: Text = text!("overlay.all_games");
pub(crate) const UNDO: Text = text!("button.undo");
pub(crate) const REDO: Text = text!("button.redo");
/// A game's line while it follows all games, and its reset's name.
const FOLLOWS_ALL: Text = text!("overlay.follows");
pub(crate) const RESET_GAME: Text = text!("overlay.reset_game");

/// What one undo step keeps: the overlays and the backdrops (module doc, One saving rule).
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    overlay: OverlaySettings,
    backdrops: Backdrops,
}

/// The page between frames (module doc).
/// Where the way back leads.
#[derive(Clone, Debug, Default)]
enum WayBack {
    #[default]
    Search,
    Page(Page),
    /// A game's page, by the game's name.
    Game(String),
}

impl WayBack {
    fn words(&self) -> &str {
        match self {
            Self::Search => t!("overlay.search"),
            Self::Page(page) => page.label(),
            Self::Game(name) => name,
        }
    }
}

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
}

impl Board {
    /// Opens for `game`'s overlay, the first of `layers` selected.
    fn open(&mut self, game: Option<GameId>, layers: &Layers) {
        *self = Self { state: Dialog::Opening, game, demo: Demo::new(), ..Self::default() };
        if let Some(first) = layers.iter().next() {
            self.edit.select(first.part);
        }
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
    if is_left || page.layers.is_empty() {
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
        page.view.overlay = Board::default();
        page.backdrop.clear();
    } else {
        page.view.overlay.state = Dialog::Open;
    }
    true
}

/// What the page keeps from where it opened: the page and game under it, the way back's words
/// and the scope list.
fn first_frame(page: &mut SettingsPage, (which, query): (Page, &str)) {
    let under = if which == Page::Games { page.view.game.clone() } else { None };
    let name_of = |game: &GameId| {
        page.texts
            .tile(game)
            .map_or_else(|| game.as_str().to_owned(), |tile| tile.game.name.clone())
    };
    let back = match &under {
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

    // The app's page head over the cards (module doc, The page).
    let room = ui.available_rect_before_wrap();
    let band = Rect::from_min_size(room.min, vec2(room.width(), tokens::HEADER_HEIGHT));
    let head_rect = panel::page_head_in(ui, band, |ui| ui.max_rect());
    let body = Rect::from_min_max(pos2(room.left(), band.bottom()), room.max);
    let inner = body.shrink2(vec2(f32::from(PAD_SIDE), f32::from(PAD_TOP)));
    let mut ui = ui.new_child(UiBuilder::new().id_salt("ui-settings overlay page").max_rect(room));
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let asked = head(&mut ui, page, head_rect, is_new).or_else(|| undo_keys(&ui));
    // An open list takes Escape first: the head's scope list consumes it as it draws, and a
    // popup of egui's own is still open (module doc, One saving rule).
    let escapes =
        ui.input(|input| input.key_pressed(Key::Escape)) && !egui::Popup::is_any_open(&egui_ctx);
    let board = &mut page.view.overlay;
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
    let cards = layout(inner);

    let seconds = now - *board.opened.get_or_insert(now);
    let moment = Demo::moment(seconds, !is_moving);
    board.sliders.clear();
    let mut ctx = Ctx {
        target: scope,
        edit: &mut board.edit,
        layers: &page.layers,
        source: board.demo.as_ref().map(|demo| demo.source(painter.places, moment)),
        pictures: &mut *painter.pictures,
        sliders: &mut board.sliders,
        now,
        recorded: Some(recorded),
    };
    picture(&mut ui, &mut ctx, cards.picture, ground.texture.as_ref());
    if let Some(body) = ui_overlay::tray::show(&mut ui, &mut ctx, cards.tray, true) {
        let room = sources::Room {
            loader: &mut page.backdrop,
            list: &mut board.list,
            scrub: &mut board.scrub,
            is_strip_new: &mut board.is_strip_new,
            game: game.as_ref(),
        };
        sources::show(&mut ui, room, body, is_held);
    }
    inspector(&mut ui, &mut ctx, cards.inspector);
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

/// The words of a scope in the list: "All games" or its game's name.
fn scope_words<'a>(scope: Option<&GameId>, name: &'a str) -> &'a str {
    if scope.is_some() { name } else { ALL_GAMES.get() }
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

/// The head (module doc, The page): the way back, "Overlay for" and the scope list, the line, Undo
/// and Redo; what the user asked of it.
fn head(ui: &mut Ui, page: &SettingsPage, rect: Rect, is_new: bool) -> Option<Asked> {
    let palette = theme::palette(ui.ctx());
    let board = &page.view.overlay;
    let mut asked = None;
    let back = controls::back_link(ui, rect, board.back.words(), "ui-settings overlay back");
    if is_new {
        back.request_focus();
    }
    if back.clicked() {
        asked = Some(Asked::Back);
    }
    let mut left = back.rect.right() + tokens::SPACE_XL;
    let label = text::line(
        ui,
        OVERLAY_FOR.get(),
        TypeRole::Label.font(),
        palette.text_primary,
        f32::INFINITY,
    );
    let label_width = label.size().x;
    ui.painter().galley(
        pos2(left, rect.center().y - label.size().y / 2.0),
        label,
        palette.text_primary,
    );
    left += label_width + tokens::SPACE_S;

    let options: Vec<&str> =
        board.scopes.iter().map(|(scope, name)| scope_words(scope.as_ref(), name)).collect();
    let mut chosen = board.scopes.iter().position(|(scope, _)| *scope == board.game).unwrap_or(0);
    let list = Rect::from_min_max(pos2(left, rect.top()), pos2(rect.right(), rect.bottom()));
    let (picked, list_right) = ui_widgets::within(ui, list, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let picked = dropdown::choose(
                ui,
                dropdown::Look::Header,
                &options,
                &mut chosen,
                OVERLAY_FOR.get(),
            );
            (picked, ui.min_rect().right())
        })
        .inner
    });
    if picked && let Some((scope, _)) = board.scopes.get(chosen) {
        asked = Some(Asked::Scope(scope.clone()));
    }

    let undo = Button::subtle(UNDO.get()).head();
    let redo = Button::subtle(REDO.get()).head();
    let buttons = undo.width(ui) + redo.width(ui) + tokens::SPACE_XS;
    let line_rect = Rect::from_min_max(
        pos2(list_right + tokens::SPACE_L, rect.top()),
        pos2(rect.right() - buttons - tokens::SPACE_L, rect.bottom()),
    );
    if whose::line(ui, line_rect, scope_line(page)) {
        asked = Some(Asked::Reset);
    }

    let ends = Rect::from_min_max(pos2(rect.right() - buttons, rect.top()), rect.max);
    let (can_undo, can_redo) = (board.history.can_undo(), board.history.can_redo());
    ui_widgets::within(ui, ends, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = tokens::SPACE_XS;
            let undone =
                ui.add_enabled_ui(can_undo, |ui| undo.tooltip(t!("overlay.undo_tip")).show(ui));
            let redone =
                ui.add_enabled_ui(can_redo, |ui| redo.tooltip(t!("overlay.redo_tip")).show(ui));
            if undone.inner.clicked() {
                asked = Some(Asked::Undo);
            } else if redone.inner.clicked() {
                asked = Some(Asked::Redo);
            }
        });
    });
    asked
}

/// Whose overlay the page shows, beside the scope list.
fn scope_line(page: &SettingsPage) -> Line<'static> {
    let overlay = &page.draft.overlay;
    match &page.view.overlay.game {
        Some(game) if overlay.game_has_own(game) => {
            Line::Own { reset: t!("button.reset"), name: RESET_GAME.get() }
        }
        Some(_) => Line::Follows(FOLLOWS_ALL.get()),
        None if overlay.defaults != InputOverlay::default() => {
            Line::Own { reset: t!("button.reset"), name: whose::RESET_BUILT_IN.get() }
        }
        None => Line::BuiltIn,
    }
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

/// Where the page's three cards stand (module doc, The page).
#[derive(Clone, Copy, Debug)]
struct Cards {
    picture: Rect,
    tray: Rect,
    inspector: Rect,
}

/// The cards in `body`: the inspector at the right as high as the body, the tray under the
/// picture at its share of the height within its least and its most, the picture above it.
fn layout(body: Rect) -> Cards {
    let inspector = Rect::from_min_max(pos2(body.right() - INSPECTOR, body.top()), body.max);
    let left = Rect::from_min_max(body.min, pos2(inspector.left() - BETWEEN, body.bottom()));
    let tray_height = (left.height() * TRAY_SHARE).clamp(tokens::TRAY_MIN, tokens::TRAY_MAX);
    let tray = Rect::from_min_max(pos2(left.left(), left.bottom() - tray_height), left.max);
    let picture = Rect::from_min_max(left.min, pos2(left.right(), tray.top() - BETWEEN));
    Cards { picture, tray, inspector }
}

/// The picture card with the canvas in it (module doc, The picture).
fn picture<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    card: Rect,
    still: Option<&TextureHandle>,
) {
    let palette = theme::palette(ui.ctx());
    ui.painter().rect(
        card,
        tokens::RADIUS_MEDIUM,
        ui_widgets::picture::PALETTE.deep,
        Stroke::new(1.0, palette.line),
        StrokeKind::Inside,
    );
    let room = card.shrink(1.0);
    let aspect = still.map_or(vec2(16.0, 9.0), TextureHandle::size_vec2);
    let fit = fitted(aspect, room);
    let ground = still.map_or(Ground::Scene, Ground::Still);
    ui_overlay::canvas::show(ui, ctx, Frame { room, fit }, (ground, PICTURE.get()));
}

/// The inspector card: the selected part's title and its sections (module doc, The page).
fn inspector<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, card: Rect) {
    let palette = theme::palette(ui.ctx());
    ui.painter().rect(
        card,
        tokens::RADIUS_MEDIUM,
        palette.panel,
        Stroke::new(1.0, palette.line),
        StrokeKind::Inside,
    );
    let layers = ctx.layers;
    let part = ctx.edit.inside().or(ctx.edit.selected);
    let layer = part.and_then(|part| layers.get(part)).or_else(|| layers.iter().next());
    let Some(layer) = layer else { return };
    ui_widgets::within(ui, card.shrink(CARD_PAD), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui_overlay::panel::title(ui, layer);
        // The gutter keeps the scroll bar off the rows' values (UL-06).
        let margin = ui_widgets::layout::scroll::with_gutter(egui::Margin::ZERO);
        // Stepping in or out starts the rows at their top.
        let visits = ctx.edit.canvas.visits();
        let rows = ScrollArea::vertical().id_salt(("ui-settings overlay rows", visits));
        rows.content_margin(margin).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(ui.available_width());
            ui_overlay::panel::sections(ui, ctx, layer, true);
        });
    });
}
