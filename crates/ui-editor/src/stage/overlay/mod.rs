//! What lies over the clip on the stage: the user's own mouse movement and key presses, drawn live over
//! the player from the clip's companion file, and their own pictures ([`films`]). None of it is burnt into
//! the video.
//!
//! - **Only with input data.** A clip with a companion `<stem>.bspinput` gets the layer: the
//!   lane under the filmstrip ([`lane`]), the Viewer's Overlay section ([`section`]) with its
//!   inspector ([`inspector`]) and the export with the overlay burnt in ([`export`]), and on the
//!   picture the layers of add-ons ([`parts`]). A clip without one shows none of them and its
//!   sidecar is never touched, but for a layer that draws from something else than the input
//!   (`backspin_contract::place::Contribution::needs_input`): it has all of it but the lane. While
//!   no add-on that is on brings a layer only the lane stands.
//!   "Remove input data" deletes the companion after one question; the look stays ([`remove`]).
//! - **Pictures need no input data**: a clip has the section while an add-on lets the user lay one over it, or
//!   one lies there already ([`has_section`]).
//! - **One overlay with parts** (`ui_overlay::Part`), one for each layer add-ons bring and one for each
//!   picture, in one list and one stack, each with its own switch, place, size and look; they move and size
//!   apart from each other. What add-ons draw has one switch beside (T and the lane's), which leaves the
//!   pictures alone. The canvas (selecting,
//!   moving, sizing, stepping into a layer's pieces, zoom) and the inspector's sections are `ui-overlay`'s, which the settings' overlay page
//!   shares; this module is what only a clip has: its track, its own overlay, its sidecar and "Look
//!   of".
//! - **The player is the canvas** while the inspector is open: the clip's picture stands for the
//!   settings' scene, the details card for their inspector ([`parts`]).
//! - **Whose look.** The clip shows its own overlay, else its game's, else the default for all
//!   games (`ui_overlay::rules`); the app hands the two defaults in
//!   ([`Editor::set_overlay_defaults`]). A change the user makes here makes the overlay the clip's
//!   own; "Reset" takes its own away, and "Use for…" makes it the one of its game or of all games
//!   ([`share`]).
//! - **Look of.** The inspector can aim at the game's overlay or at the one for all games instead
//!   ([`Overlay::scope`], [`Aim`]). The picture and every control then show that overlay and a
//!   change goes into it; the stage tells the app, which writes the settings
//!   ([`super::EditorAction::OverlayDefaults`]). Closing the inspector aims at the clip again.
//!   "Settings" beside it opens the settings' page of the same look with the same part picked, whose way
//!   back leads here again ([`super::EditorAction::OverlaySettings`]).
//! - **One saving model.** A change shows at once and is saved at once: [`tick`] writes the
//!   clip's sidecar (`overlay`) whenever the clip's own differs from the file, one write at a
//!   time, and tells the app the defaults whenever they differ from the ones it knows; neither
//!   while a pointer button is down, so a drag of a part or of a slider writes once when it
//!   ends. A write that fails puts the file's value back and says so. Leaving the clip writes
//!   what is still open.
//! - **Cost.** A part's mesh is built only when the frame on screen, the look or the part's
//!   place changes; a paused clip draws the meshes it has. The add-ons draw ahead of a clip that
//!   plays (`ui_overlay::frames`), and the layers go on without the page then ([`over`]). Nothing here asks for a repaint but
//!   the dwell that shows a part's outline (`ui_overlay::part`).

pub(super) mod export;
pub(super) mod films;
pub(super) mod inspector;
pub(super) mod lane;
pub(super) mod section;
pub(super) mod share;

use std::rc::Rc;

use backspin_contract::clip;
use bsp_i18n::{Text, t, text};
use bsp_model::clip::{InputOverlay, Sidecar};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::OverlaySettings;
use bsp_model::time::TimeSpan;
use egui::{Context, Painter, Rect, Ui};
use ui_overlay::adding::{Adding, Seen, Wants};
use ui_overlay::canvas::Ground;
use ui_overlay::drawn::LayerShown;
use ui_overlay::film;
use ui_overlay::frames::{Moment, Runs, Steps};
use ui_overlay::layers::{LayerOf, Layers};
use ui_overlay::rules::{self, Whose};
use ui_overlay::{Ctx, Editing, Plays, Source, Target};
use ui_player::{Player, PlayerState, fit};
use ui_view::Added;

use super::act::Intent;
use super::jobs::Op;
use super::session::{Cut, Delete, Session};
use super::video::Frame;
use super::{Editor, EditorAction, Shows, Stage};
use crate::input::{self, Arrived, Layer};
use crate::logic::keys::Command;

/// The picture while it is the canvas, as screen readers name it.
pub(super) const PICTURE: Text = text!("overlay.picture");

/// The overlays before a drag, which Escape puts back (UI-07), or before "Use for…".
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Before {
    own: Option<InputOverlay>,
    defaults: OverlaySettings,
}

/// Where "Remove input data" stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Removal {
    Idle,
    /// The question is open; `is_new` on the frame it opens.
    Asking {
        is_new: bool,
    },
    Writing,
}

/// The words the section and the inspector write every frame, made once per clip and language
/// (UR-02).
pub(super) struct Words {
    /// "Counter-Strike 2".
    pub game: String,
    /// "Reset to Counter-Strike 2".
    pub reset_to_game: String,
    /// "Follows Counter-Strike 2".
    pub follows_game: String,
    /// "Settings for Counter-Strike 2".
    pub settings_of_game: String,
}

/// The open clip's input overlay: its track, its own look and what is in progress.
pub(super) struct Overlay {
    pub layer: Layer,
    /// The clip's own overlay as the user has it now; `None` follows the game's or the default.
    pub own: Option<InputOverlay>,
    /// The clip's own overlay in its sidecar, as it is once the write on its way has landed.
    pub written: Option<InputOverlay>,
    pub is_writing: bool,
    /// The pictures on the card, the one on its way and the one the user asks for ([`films`]).
    pub shown: films::Shown,
    pub adding: Adding<Whose>,
    pub wants: Option<Wants>,
    /// Those whose files lie beside the clip, as far as its look had them since it opened.
    pub seen: Seen,
    /// Whom the user wants to use the clip's look for, and what "Undo" takes back ([`share`]).
    pub sharing: Option<Whose>,
    pub shared: Option<share::Undo>,
    /// The parts' drags, the part the inspector shows, the canvas and the drawn parts.
    pub edit: Editing<Before>,
    /// The last page drawn in the inspector. A new part or stage starts at the top.
    scroll_page: Option<(ui_overlay::Part, ui_overlay::canvas::Stage)>,
    /// Whose overlay the inspector aims at (module doc, Look of).
    pub scope: Whose,
    pub removal: Removal,
    pub lane: lane::Drawn,
    pub words: Words,
}

impl Words {
    fn of(game: &str) -> Self {
        Self {
            game: game.to_owned(),
            reset_to_game: ui_overlay::whose::reset_to(game),
            follows_game: ui_overlay::whose::follows(game),
            settings_of_game: t!("overlay.settings_for", name = game),
        }
    }
}

impl Overlay {
    fn new(layer: Layer, sidecar: &Sidecar) -> Self {
        Self {
            layer,
            own: sidecar.overlay.clone(),
            written: sidecar.overlay.clone(),
            is_writing: false,
            shown: films::Shown::default(),
            adding: Adding::default(),
            wants: None,
            seen: Seen::default(),
            sharing: None,
            shared: None,
            edit: Editing::default(),
            scroll_page: None,
            scope: Whose::Clip,
            removal: Removal::Idle,
            lane: lane::Drawn::default(),
            words: Words::of(&sidecar.game_name),
        }
    }

    /// Writes its words again, in the language in use now.
    pub(super) fn write_words(&mut self) {
        self.words = Words::of(&self.words.game);
        if let Some(shared) = &mut self.shared {
            shared.write_words();
        }
    }

    /// Closes the inspector; the next one aims at the clip again.
    pub(super) fn close(&mut self) {
        self.edit.close();
        self.scroll_page = None;
        self.scope = Whose::Clip;
    }

    /// The overlay the inspector aims at, as the editing's target (module doc, Look of).
    fn aim<'a>(
        own: &'a mut Option<InputOverlay>,
        scope: Whose,
        sidecar: &'a Sidecar,
        defaults: &'a mut OverlaySettings,
    ) -> Aim<'a> {
        Aim { own, scope, game: &sidecar.game, defaults }
    }
}

/// The overlay a change on the open clip goes into: the clip's own, its game's or the one for
/// all games (module doc, Whose look, Look of).
pub(super) struct Aim<'a> {
    own: &'a mut Option<InputOverlay>,
    scope: Whose,
    game: &'a GameId,
    defaults: &'a mut OverlaySettings,
}

impl Target for Aim<'_> {
    type Before = Before;

    fn overlay(&self) -> &InputOverlay {
        home(self.own.as_ref(), self.scope, self.game, self.defaults)
    }

    fn set(&mut self, overlay: InputOverlay) {
        match self.scope {
            Whose::Clip => *self.own = Some(overlay),
            Whose::Game => self.defaults.set_for_game(self.game, overlay),
            Whose::All => self.defaults.set_for_all(overlay),
        }
    }

    fn before(&self) -> Before {
        Before { own: self.own.clone(), defaults: self.defaults.clone() }
    }

    fn restore(&mut self, before: Before) {
        *self.own = before.own;
        *self.defaults = before.defaults;
    }
}

/// The overlay a clip of `game` shows while its own is `own` and the inspector aims at `scope`.
pub(super) fn home<'a>(
    own: Option<&'a InputOverlay>,
    scope: Whose,
    game: &GameId,
    defaults: &'a OverlaySettings,
) -> &'a InputOverlay {
    match scope {
        Whose::Clip => rules::shown(own, game, defaults),
        Whose::Game => defaults.for_game(game),
        Whose::All => &defaults.defaults,
    }
}

/// What the overlay shows this frame: the layer's switch and whose it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Look {
    pub is_on: bool,
    /// Whose overlay the clip shows by itself, and whose the inspector aims at.
    pub whose: Whose,
    pub scope: Whose,
}

/// The look of the open clip's overlay.
pub(super) fn look(session: &Session, defaults: &OverlaySettings) -> Option<Look> {
    let overlay = session.overlay.as_ref()?;
    let own = overlay.own.as_ref();
    let game = &session.entry.sidecar.game;
    let shown = home(own, overlay.scope, game, defaults);
    Some(Look { is_on: shown.on, whose: rules::whose(own, game, defaults), scope: overlay.scope })
}

/// The overlay the open clip shows.
pub(super) fn overlay_of<'a>(stage: &'a Stage<'_>) -> Option<&'a InputOverlay> {
    let overlay = stage.session.overlay.as_ref()?;
    let game = &stage.session.entry.sidecar.game;
    Some(home(overlay.own.as_ref(), overlay.scope, game, stage.overlay_defaults))
}

/// Changes the overlay the open clip shows as the user asked (module doc, Whose look).
pub(super) fn change(stage: &mut Stage<'_>, change: impl FnOnce(&mut InputOverlay)) {
    let session = &mut *stage.session;
    if let Some(overlay) = session.overlay.as_mut() {
        let sidecar = &session.entry.sidecar;
        Overlay::aim(&mut overlay.own, overlay.scope, sidecar, stage.overlay_defaults)
            .change(change);
    }
}

/// The editing of the open clip's overlay for this frame (`ui_overlay::Ctx`) and the picture on its way; `None`
/// while the app has no add-ons.
pub(super) fn ctx<'s>(stage: &'s mut Stage<'_>) -> Option<(Ctx<'s, Aim<'s>>, &'s Adding<Whose>)> {
    let (moment, at, plays) = (moment(stage), time_shown(stage.player), plays(stage));
    let painter = stage.painter.as_mut()?;
    let session = &mut *stage.session;
    let sidecar = &session.entry.sidecar;
    let Overlay { layer, own, shown, adding, scope, edit, .. } = session.overlay.as_mut()?;
    let clip = clip::ClipId(session.entry.id.as_u128());
    let places = painter.places;
    let source = |ready: &'s input::Ready| Source { clip, input: &ready.about, moment, places };
    let ctx = Ctx {
        target: Overlay::aim(own, *scope, sidecar, stage.overlay_defaults),
        edit,
        layers: stage.layers,
        source: layer.ready().map(source),
        plays,
        films: film::Shown { at: Some((at, sidecar.duration)), screens: shown },
        pictures: &mut *painter.pictures,
        sliders: &mut *stage.sliders,
        now: stage.tick.now,
        recorded: stage.recorded_keys,
    };
    Some((ctx, adding))
}

/// How the layers go on with the pictures of a clip that plays while the page stands still; `None` while the
/// clip stands or the user arranges a layer.
fn plays(stage: &Stage<'_>) -> Option<Plays> {
    let is_playing = stage.player.state() == PlayerState::Playing;
    let is_editing = stage.session.overlay.as_ref()?.edit.selected.is_some();
    let head = stage.player.head();
    let paint = move |painter: &Painter, rect, shapes| head.paint_over(painter, rect, shapes);
    (is_playing && !is_editing).then(|| Box::new(paint) as Plays)
}

/// What of the open clip is on the screen, and how it runs.
fn moment(stage: &Stage<'_>) -> Moment {
    let sidecar = &stage.session.entry.sidecar;
    let runs = match stage.player.state() {
        PlayerState::Playing if stage.player.rate().is_backward() => Runs::Back,
        PlayerState::Playing => Runs::Forward,
        _ => Runs::Stands,
    };
    let steps = Steps::of(sidecar.video.frame_rate);
    Moment::new(time_shown(stage.player), runs, steps, sidecar.duration)
}

/// The layers of add-ons over the picture in `room` (module doc): handled by the user in
/// the panel view, only shown in full screen. A click on a part plays and pauses and a double-click
/// switches full screen, as on the picture around it. While the inspector is open the picture is
/// the canvas (module doc, The player is the canvas): a click selects a part, a double-click on one
/// with pieces steps into them, and a click on the picture's ground plays and pauses as before.
pub(super) fn parts(ui: &mut Ui, stage: &mut Stage<'_>, room: Rect, frame: Frame) {
    let mut is_editing = false;
    if let Some(overlay) = stage.session.overlay.as_mut() {
        overlay.edit.begin();
        is_editing = overlay.edit.selected.is_some();
    }
    if stage.session.shows == Shows::Nothing {
        return;
    }
    let is_live = frame == Frame::Panel;
    let can_play = !matches!(stage.player.state(), PlayerState::Failed(_) | PlayerState::Loading);
    if is_editing && is_live {
        let Some(fit) = picture_in(stage, room) else { return };
        let Some((mut ctx, _)) = ctx(stage) else { return };
        let frame = ui_overlay::canvas::Frame { room, fit };
        let shown = ui_overlay::canvas::show(ui, &mut ctx, frame, (Ground::Video, PICTURE.get()));
        let is_in = ctx.edit.inside().is_some();
        if !is_in && shown.ground.double_clicked() {
            stage.intents.push(Intent::Fullscreen);
        } else if !is_in && shown.ground.clicked() && can_play {
            stage.intents.push(Intent::Key(Command::TogglePlay));
        }
        return;
    }
    let Some(picture) = picture_in(stage, room) else { return };
    let Some((mut ctx, _)) = ctx(stage) else { return };
    let pressed = ui_overlay::canvas::lying(ui, &mut ctx, picture, LayerOf::is_on, is_live);
    for (_, response) in pressed {
        if response.double_clicked() {
            stage.intents.push(Intent::Fullscreen);
        }
        if response.clicked() && can_play {
            stage.intents.push(Intent::Key(Command::TogglePlay));
        }
    }
}

/// Where the clip's frame stands in `room` this frame: zoomed with the canvas while the inspector
/// is open in the panel view, else fitted (`ui_player::fit`).
pub(super) fn frame_in(stage: &Stage<'_>, ui: &Ui, room: Rect, frame: Frame) -> Option<Rect> {
    let overlay = stage.session.overlay.as_ref()?;
    if frame != Frame::Panel || overlay.edit.selected.is_none() {
        return None;
    }
    let fit = picture_in(stage, room)?;
    Some(ui_overlay::canvas::picture(ui, &overlay.edit, fit))
}

/// The clip's picture as it is fitted into `room`; `None` while it has no size.
pub(super) fn picture_in(stage: &Stage<'_>, room: Rect) -> Option<Rect> {
    let video = &stage.session.entry.sidecar.video;
    let picture = fit(room, video.width.max(1), video.height.max(1));
    (picture.width() >= 1.0 && picture.height() >= 1.0).then_some(picture)
}

/// What the stage shows of the open clip's overlay, for the walkthroughs.
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayShown {
    /// The layer's switch.
    pub is_on: bool,
    /// The clip has an overlay of its own.
    pub is_own: bool,
    /// Whose overlay the inspector aims at.
    pub scope: Whose,
    pub track: TrackShown,
    /// The layers on the last frame drawn, each under its add-on's and its own name.
    pub layers: Vec<(String, LayerShown)>,
    /// The strokes that hatch the typing guard's spans on the lane.
    pub hatches: usize,
}

impl OverlayShown {
    /// The layer `name` (`<add-on>/<contribution>`) on the last frame drawn.
    pub fn layer(&self, name: &str) -> LayerShown {
        let own = self.layers.iter().find(|(own, _)| own == name);
        own.map(|(_, shown)| shown.clone()).unwrap_or_default()
    }

    /// The clip's track is read and its lane drawn from it.
    pub fn is_ready(&self) -> bool {
        self.track != TrackShown::Loading
    }

    /// Every part the overlay shows was drawn on the last frame from the track's span.
    pub fn is_traced(&self) -> bool {
        self.track == TrackShown::Traced
    }
}

/// How far the open clip's track is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackShown {
    /// Not read yet, or unreadable.
    Loading,
    /// Read: the lane is drawn from it.
    Read,
    /// Every part that is on and has data in the track was drawn on the last frame as its add-on
    /// drew it for its time. A part's flag of an earlier frame does not count: a frame that draws
    /// no part (the picture's reveal, a write that holds the picture) leaves none drawn.
    Traced,
}

/// What `session` shows of its overlay with `layers`; `None` where there is neither input data nor a
/// layer that does without.
pub(super) fn shown(
    session: &Session,
    defaults: &OverlaySettings,
    layers: &Layers,
) -> Option<OverlayShown> {
    let overlay = session.overlay.as_ref()?;
    if layers.is_empty() && !overlay.layer.has_track() {
        return None;
    }
    let look = look(session, defaults)?;
    let shows = home(overlay.own.as_ref(), overlay.scope, &session.entry.sidecar.game, defaults);
    let drawn = layers.iter().map(|layer| (layer, overlay.edit.shown(layer.part)));
    let drawn: Vec<_> = drawn.collect();
    let track = if overlay.layer.ready().is_none() {
        TrackShown::Loading
    } else {
        let mut on = drawn.iter().filter(|(layer, _)| layer.look(shows).on);
        let is_traced = look.is_on
            && on.clone().any(|(_, shown)| shown.rect.is_some())
            && on.all(|(_, shown)| shown.is_traced);
        if is_traced { TrackShown::Traced } else { TrackShown::Read }
    };
    Some(OverlayShown {
        is_on: look.is_on,
        is_own: overlay.own.is_some(),
        scope: overlay.scope,
        track,
        layers: drawn.into_iter().map(|(layer, shown)| (layer.name.clone(), shown)).collect(),
        hatches: overlay.lane.hatches,
    })
}

/// Who draws over the picture of `stage`'s clip now: the add-ons whose layers are on.
pub(super) fn on_picture(stage: &Stage<'_>) -> Vec<Rc<Added>> {
    let (session, defaults) = (&*stage.session, &*stage.overlay_defaults);
    let Some(overlay) = session.overlay.as_ref() else { return Vec::new() };
    if !look(session, defaults).is_some_and(|look| look.is_on) {
        return Vec::new();
    }
    let shows = home(overlay.own.as_ref(), overlay.scope, &session.entry.sidecar.game, defaults);
    let on = stage.layers.iter().filter(|layer| layer.look(shows).on);
    on.map(|layer| Rc::clone(&layer.added)).collect()
}

/// Gives the session just opened its overlay, with the clip's input data when it has any (module
/// doc, Only with input data).
pub(super) fn attach(editor: &mut Editor) {
    let Some(session) = editor.session.as_mut() else { return };
    let video = session.entry.video_path.as_path();
    let jobs = (&editor.env.spawner, &editor.done);
    let layer = if input::has_track(&session.entry) {
        Layer::open(session.entry.id, video, session.entry.sidecar.duration, jobs)
    } else {
        Layer::missing()
    };
    session.overlay = Some(Overlay::new(layer, &session.entry.sidecar));
}

/// Takes what a job read of the track of clip `id`.
pub(super) fn arrived(editor: &mut Editor, id: ClipId, arrived: Arrived) {
    let session = editor.session.as_mut().filter(|session| session.entry.id == id);
    if let Some(overlay) = session.and_then(|session| session.overlay.as_mut()) {
        overlay.layer.arrived(arrived);
    }
}

/// T and the two switches: the layer on or off, where there is something to show.
pub(super) fn toggle(editor: &mut Editor) {
    let Some(session) = editor.session.as_mut().filter(|_| !editor.layers.is_empty()) else {
        return;
    };
    if let Some(overlay) = session.overlay.as_mut() {
        let defaults = &mut editor.overlay_defaults;
        let sidecar = &session.entry.sidecar;
        let mut aim = Overlay::aim(&mut overlay.own, overlay.scope, sidecar, defaults);
        aim.change(|overlay| overlay.on = !overlay.on);
    }
}

/// Whether the Viewer has the section: something lies over the clip, or the user can lay something there.
pub(super) fn has_section(stage: &Stage<'_>) -> bool {
    let has_kinds = !stage.layers.is_empty() || !stage.layers.films().is_empty();
    overlay_of(stage).is_some_and(|look| has_kinds || look.films.iter().next().is_some())
}

/// The part the inspector shows, while its add-on is on and the look aimed at has it.
pub(super) fn selected(stage: &Stage<'_>) -> Option<ui_overlay::Part> {
    let part = stage.session.overlay.as_ref()?.edit.selected?;
    let is_there = stage.layers.get(part).is_some()
        || film::of(&overlay_of(stage)?.films, part)
            .is_some_and(|film| !stage.layers.hides(film.addon()));
    is_there.then_some(part)
}

/// Leave the inspector and restore the clip's scope, keeping all edits.
pub(super) fn back_to_details(session: &mut Session) -> bool {
    let Some(overlay) = session.overlay.as_mut() else { return false };
    if overlay.edit.selected.is_none() {
        return false;
    }
    overlay.close();
    true
}

/// Escape, one step back: closes the shortcut sheet or gives a drag up, goes from Keys to Layout or
/// back to Fit, else closes the inspector; whether it did one of them.
pub(super) fn escape(session: &mut Session, defaults: &mut OverlaySettings) -> bool {
    let Some(overlay) = session.overlay.as_mut() else { return false };
    let Overlay { own, scope, edit, .. } = overlay;
    let mut aim = Overlay::aim(own, *scope, &session.entry.sidecar, defaults);
    if ui_overlay::escape(edit, &mut aim) {
        return true;
    }
    back_to_details(session)
}

/// When what add-ons draw over a clip changes, in the clip's time.
#[derive(Default)]
pub(super) struct Over {
    /// Another drawing shows, for which the window needs no page.
    pub changes: Vec<TimeSpan>,
    /// A layer comes or goes, which the page has to see.
    pub turns: Vec<TimeSpan>,
}

/// When the layers over the open clip change while it plays, in order. `None` while the page has to be drawn with
/// every picture: the user arranges a layer, or only a page can paint one (`ui_overlay::Editing::changes`).
pub(super) fn over(editor: &Editor) -> Option<Over> {
    let mut over = Over::default();
    let session = editor.session.as_ref().filter(|own| own.shows != Shows::Nothing);
    let Some((session, overlay)) = session.and_then(|own| Some((own, own.overlay.as_ref()?)))
    else {
        return Some(over);
    };
    let Overlay { own, scope, edit, .. } = overlay;
    if edit.selected.is_some() && !editor.layers.is_empty() {
        return None;
    }
    let shows = home(own.as_ref(), *scope, &session.entry.sidecar.game, &editor.overlay_defaults);
    for layer in editor.layers.iter().filter(|layer| layer.is_on(shows)) {
        let (changes, turns) = edit.changes(layer.part)?;
        over.changes.extend_from_slice(changes);
        over.turns.extend_from_slice(turns);
    }
    over.changes.sort_unstable();
    Some(over)
}

/// The times at which a picture over the open clip comes and goes: the page draws then, also while nothing else
/// of it moves.
pub(super) fn changes(editor: &Editor) -> Vec<TimeSpan> {
    let session = editor.session.as_ref();
    let Some((session, overlay)) = session.and_then(|own| Some((own, own.overlay.as_ref()?)))
    else {
        return Vec::new();
    };
    let sidecar = &session.entry.sidecar;
    let defaults = &editor.overlay_defaults;
    let shows = home(overlay.own.as_ref(), overlay.scope, &sidecar.game, defaults);
    let films = shows.films.iter().filter(|film| film.on);
    films.filter_map(|film| film.shows_in(sidecar.duration)).flatten().collect()
}

/// The time on screen: the frame shown, else the player's position.
pub(super) fn time_shown(player: &Player) -> TimeSpan {
    player.shown().map_or_else(|| player.position(), |shown| shown.at)
}

/// The frame's end: writes the clip's own overlay when it differs from the file and tells the
/// app the defaults when they differ from the ones it knows (module doc, One saving model).
pub(super) fn tick(editor: &mut Editor, ctx: &Context) {
    films::ask(editor, ctx);
    share::ask(editor);
    let is_held = ctx.input(|input| input.pointer.any_down());
    if !is_held {
        flush(editor, false);
    }
}

/// Writes the clip's own overlay when the file holds another, and tells the app the defaults
/// (module doc, One saving model). `is_leaving` writes behind a write on its way too: the
/// session that would follow it up ends, and what nobody can bring back any more goes.
pub(super) fn flush(editor: &mut Editor, is_leaving: bool) {
    if editor.overlay_defaults != editor.overlay_told {
        editor.overlay_told.clone_from(&editor.overlay_defaults);
        let defaults = Box::new(editor.overlay_defaults.clone());
        editor.actions.push(EditorAction::OverlayDefaults(defaults));
    }
    let Some(session) = editor.session.as_mut() else { return };
    let Some(overlay) = session.overlay.as_mut() else { return };
    if session.delete == Delete::Writing
        || session.cut == Cut::Writing
        || overlay.removal == Removal::Writing
    {
        return;
    }
    if (!overlay.is_writing || is_leaving) && overlay.own != overlay.written {
        overlay.written.clone_from(&overlay.own);
        overlay.is_writing = true;
        let op = Op::Overlay(overlay.own.clone().map(Box::new));
        editor.writes.push(&session.entry, op, (&editor.env.spawner, &editor.done));
    }
    if is_leaving {
        films::tidy(editor);
    }
}

/// A write of the overlay landed (`is_written`) or failed: a failure puts the file's value back.
pub(super) fn settled(session: &mut Session, is_written: bool) {
    if let Some(overlay) = session.overlay.as_mut() {
        overlay.is_writing = false;
        if !is_written {
            overlay.own.clone_from(&session.entry.sidecar.overlay);
            overlay.written.clone_from(&session.entry.sidecar.overlay);
        }
    }
}

/// "Remove input data", answered with yes: the companion file goes, the clip and its look stay (module
/// doc, Only with input data).
pub(super) fn remove(editor: &mut Editor) {
    let Some(session) = editor.session.as_mut() else { return };
    let Some(overlay) = session.overlay.as_mut() else { return };
    overlay.close();
    overlay.removal = Removal::Writing;
    editor.writes.push(&session.entry, Op::RemoveInput, (&editor.env.spawner, &editor.done));
}

/// The removal landed (`is_removed`: what draws from the input leaves) or failed (it stays as it was).
pub(super) fn removed(session: &mut Session, is_removed: bool) {
    let Some(overlay) = session.overlay.as_mut() else { return };
    overlay.removal = Removal::Idle;
    if is_removed {
        overlay.layer = Layer::missing();
        overlay.lane = lane::Drawn::default();
    }
}
