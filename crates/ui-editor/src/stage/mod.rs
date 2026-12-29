//! [`Editor`]: the stage the app shell holds. It owns the player, the open clip's session, the
//! strips, the first frames and the jobs, and draws one of its two pages of the open clip each
//! frame it is shown ([`Mode`]): the Viewer or Trim.
//!
//! # One stage, two pages
//! The Viewer and Trim are one object over one session and one player, so going between them (E,
//! the Trim button, the back button) changes only what is drawn: the decoder, the position, the
//! playing state, the listening level and the speed stay as they are (UM-02: one player for the
//! app's lifetime, no reopen). Both pages stand on one grid ([`layout`]): the header, the picture
//! panel, the side panel and the bottom panel with the filmstrip ([`strip`]) and the control row.
//! Trim draws them as a page over the whole window; the Viewer draws them as an overlay over the
//! library the app keeps drawing under it: a scrim, a card with the picture and the bottom panel,
//! the chevrons beside it and the details panel ([`viewer`]). A clip with input data has its input
//! overlay on both ([`overlay`]): the lane under the filmstrip, and the mouse pad and the keyboard
//! over the picture.
//!
//! - **Where a page was opened from.** [`Editor::enter`] names the page the app opened; Trim
//!   reached from the Viewer goes back to the Viewer, one opened by the app closes.
//! - **Full screen** is the window's own (`ViewportCommand::Fullscreen`), from the Viewer's
//!   button and a double-click on the picture; the picture then takes the whole stage and the
//!   full-screen player ([`full`]) stands over it. Escape and a double-click leave it; a stage that
//!   closes leaves it with its next frame.
//! - **Playing on.** Previous and Next open the next clip playing when the one before played,
//!   paused when it was paused.
//! - **Points not saved yet.** Trim's start and end are saved only into a file (`files`). The
//!   points of a clip the user leaves without a save stay with the stage for the app's run and come
//!   back when the clip opens again (UW-07); Cancel and a cut drop them.
//!
//! A frame runs in this order: the finished jobs are taken (their toasts and actions), the kept
//! part's end is kept ([`act::bounds`]), the keys become commands, the parts draw and record what
//! the user did as intents ([`act`]), the intents are applied, and the strips of the clip and its
//! neighbours are asked for, kept or let go.
//!
//! - [`layout`]: where the parts sit. [`head`]: Trim's header. [`video`]: the picture, its skeleton
//!   and its states. [`viewer`]: the Viewer's overlay, side panel and control row. [`trim`]: Trim's
//!   side panel and control row. [`strip`]: the filmstrip of both pages, its popup and its presses.
//!   [`parts`]: what both pages draw alike. [`dialog`]: the stage's questions. [`kept`]: what
//!   carries over to the next clip and the next start. [`files`]: what the user asks of the clip's
//!   files. [`jobs`]: the work off the UI thread. [`full`]: the full-screen player. [`overlay`]:
//!   the input overlay. [`remote`]: a clip played from its copy. [`on_copy`]: Trim's saves of such
//!   a clip, which the app makes. [`presets`]: the Export list of both pages and full screen.
//!   [`adds`]: what add-ons add to the clip, with [`lanes`] under the filmstrip and [`details`]
//!   under its preview.

mod act;
mod adds;
mod ahead;
mod choice;
mod details;
mod dialog;
mod files;
mod full;
mod head;
pub(crate) mod jobs;
mod kept;
mod lanes;
mod language;
mod layer_look;
mod layers;
pub mod layout;
mod mode;
mod on_copy;
pub mod overlay;
mod parts;
mod presets;
mod receive;
mod remote;
mod session;
mod shell;
mod strip;
mod trim;
mod video;
mod viewer;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use bsp_i18n::{Language, language};
use bsp_model::clip::Trim;
use bsp_model::clip::overlay::{KeySet, Place};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{ExportPreset, LayerSettings, OverlaySettings};
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use egui::{Id, Rect, Ui};
use ui_player::{Listening, Player};
use ui_theme::toasts::Toasts;
use ui_view::Painter;

use crate::firsts::{FirstFrames, FirstKey};
use crate::logic::export::Labels;
use crate::strips::{self, StripKey, Strips};
use act::Intent;
pub use jobs::{ClipFiles, DiskFiles};
use jobs::{Done, Writes};
use kept::TrimSwitches;
pub use kept::{Playback, TrackLevel};
use layout::{Lanes, Places};
use mode::Fullscreen;
pub use mode::{Mode, Shows};
pub use on_copy::{CopyJob, CopySave, JobState};
pub use overlay::{OverlayShown, TrackShown};
pub use parts::play_disc_id;
use receive::Saving;
pub use remote::{Buffered, Fare, Opened, Opener, RemoteClip, RemoteStream, open_on_thread};
use session::{Course, Session};
pub use shell::{EditorAction, EditorEnv, Neighbour, OpenClip};
pub use viewer::CopyLine;

/// One frame of the stage.
pub struct Shown {
    pub actions: Vec<EditorAction>,
    /// Where the page's parts stood.
    pub places: Places,
    /// Where toasts may stand: the picture panel's room (UL-14).
    pub toasts: Rect,
}

/// The pass and input time of one frame.
#[derive(Clone, Copy, Debug)]
struct Tick {
    pass: u64,
    now: f64,
}

pub struct Editor {
    env: EditorEnv,
    /// The language its kept words are written in ([`language::follow`]).
    language: &'static Language,
    player: Player,
    session: Option<Session>,
    mode: Mode,
    /// The page the app opened: Trim goes back to it.
    opened_as: Mode,
    /// The next open plays at once: the clip it replaces played.
    plays_on: bool,
    switches: TrimSwitches,
    /// Trim's points of clips the user left without a save (module doc, Points not saved yet).
    drafts: HashMap<ClipId, Trim>,
    fullscreen: Fullscreen,
    full: full::Full,
    /// The strips' cell height in pixels, from the last frame's pixels per point.
    strip_height: u16,
    /// Clips the player opened, for the walkthroughs that prove a switch reopens nothing.
    opens: u64,
    strips: Strips,
    firsts: FirstFrames,
    writes: Writes,
    done: Sender<Done>,
    inbox: Receiver<Done>,
    levels: Vec<TrackLevel>,
    /// The input overlay of the clips without their own (`overlay`, Whose look), and those the app
    /// and the stage last agreed on: a difference is the user's change here, told to the app
    /// ([`EditorAction::OverlayDefaults`]).
    overlay_defaults: OverlaySettings,
    overlay_told: OverlaySettings,
    /// The layers' switches of the clips without their own, and those the app was told of
    /// ([`EditorAction::LayerDefaults`]).
    layer_defaults: LayerSettings,
    layers_told: LayerSettings,
    /// The keys the open clip's game records ("Keys to record"), as the app last told them;
    /// the key picker marks the others.
    recorded_keys: Option<KeySet>,
    /// The new clip being written.
    saving: Option<Saving>,
    /// "Save with overlay": the one that runs, and how the last one ended.
    exports: overlay::export::Exports,
    /// The export presets in menu order, as the app last told them ([`Self::set_presets`]).
    presets: Vec<ExportPreset>,
    /// The Export list's state (`presets`).
    list: presets::List,
    /// The sliders drawn last frame: they keep the arrow keys while focused.
    sliders: Vec<Id>,
    intents: Vec<Intent>,
    actions: Vec<EditorAction>,
    /// The open clip's copy, while its video is not on this PC (`remote`).
    remote: Option<remote::Remote>,
    /// What the stage remembers of add-ons' lanes and panels.
    adds: adds::Adds,
    /// The layers of add-ons over the picture.
    layers: layers::Layers,
    /// The app's trim of the open clip's copy, as the app last said (`on_copy`).
    copy_job: Option<CopyJob>,
}

impl Editor {
    /// An editor on `env`, drawing through `player` (the app passes `Player::new` with its sound;
    /// tests pass a player with a recording surface).
    pub fn new(env: EditorEnv, player: Player) -> Self {
        let (done, inbox) = mpsc::channel();
        let writes = Writes::new(Arc::clone(&env.files));
        Self {
            env,
            language: language(),
            player,
            session: None,
            mode: Mode::default(),
            opened_as: Mode::default(),
            plays_on: false,
            switches: TrimSwitches::default(),
            drafts: HashMap::new(),
            fullscreen: Fullscreen::default(),
            full: full::Full::default(),
            strip_height: strips::pixel_height(1.0),
            opens: 0,
            strips: Strips::default(),
            firsts: FirstFrames::default(),
            writes,
            done,
            inbox,
            levels: Vec::new(),
            overlay_defaults: OverlaySettings::default(),
            overlay_told: OverlaySettings::default(),
            layer_defaults: LayerSettings::default(),
            layers_told: LayerSettings::default(),
            recorded_keys: None,
            saving: None,
            exports: overlay::export::Exports::default(),
            presets: Vec::new(),
            list: presets::List::default(),
            sliders: Vec::new(),
            intents: Vec::new(),
            actions: Vec::new(),
            remote: None,
            adds: adds::Adds::default(),
            layers: layers::Layers::default(),
            copy_job: None,
        }
    }

    /// Shows `mode` from now on, as the page the app opened (module doc).
    pub fn enter(&mut self, mode: Mode) {
        self.mode = mode;
        self.opened_as = mode;
    }

    /// The page drawn.
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Opens `clip` in place of the open one, whose unsaved points are kept (UW-07); it plays at
    /// once when the clip it replaces played (module doc, Playing on). A first frame decoded
    /// ahead shows at once (US-03).
    pub fn open(&mut self, clip: OpenClip) {
        self.open_from(clip, None);
    }

    /// Opens `clip`, whose video is not on this PC, from its copy (`remote`) as [`Self::open`]
    /// opens a clip from its file.
    pub fn open_remote(&mut self, clip: OpenClip, copy: RemoteClip) {
        self.open_from(clip, Some(copy));
    }

    fn open_from(&mut self, clip: OpenClip, copy: Option<RemoteClip>) {
        let plays = std::mem::take(&mut self.plays_on);
        self.leave();
        let OpenClip { entry, title, previous, next, place } = clip;
        self.opens += 1;
        if let Some(copy) = copy {
            let ctx = self.env.spawner.ctx();
            let wake = Arc::new(move || ctx.request_repaint());
            self.remote = Some(remote::Remote::start(copy, wake));
        } else {
            self.player.open(&entry.video_path);
            jobs::facts(entry.id, &entry.video_path, (&self.env.spawner, &self.done));
        }
        let now = self.env.clock.wall_now();
        let mut session =
            Session::new((entry, title, place), [previous, next], now, self.env.utc_offset_minutes);
        session.course = if plays { Course::PlayWhenReady } else { Course::Plays };
        if let Some(draft) = self.drafts.get(&session.entry.id) {
            session.restore(*draft);
        }
        self.session = Some(session);
        overlay::attach(self);
        self.full.switched();
        ahead::strips(self);
        ahead::firsts(self);
    }

    /// Back in the Viewer returns to the clip details before leaving the clip.
    pub fn back_to_details(&mut self) -> bool {
        self.session
            .as_mut()
            .is_some_and(|session| session.looks.close() || overlay::back_to_details(session))
    }

    /// Closes the clip: its unsaved points are kept, the player, the strips and the first frames
    /// let go (UM-02), and the window leaves full screen with the next frame.
    pub fn close(&mut self) {
        self.leave();
        self.plays_on = false;
        self.strips.clear();
        self.firsts.clear();
        if self.fullscreen.is_on {
            self.fullscreen.set(false);
        }
    }

    /// Clips the player opened since the stage was made.
    pub fn player_opens(&self) -> u64 {
        self.opens
    }

    /// What the picture showed in the last frame drawn.
    pub fn shows(&self) -> Shows {
        self.session.as_ref().map_or(Shows::Nothing, |session| session.shows)
    }

    /// What the app's trim of the open clip's copy does now; the app says so every frame, and
    /// `None` while there is none (`on_copy`).
    pub fn set_copy_job(&mut self, job: Option<CopyJob>) {
        self.copy_job = job;
    }

    /// The titles of the open clip and its neighbours anew, after a switch of the language.
    pub fn retitle(&mut self, title: impl Fn(&ClipEntry) -> String) {
        language::retitle(self, title);
    }

    /// The app cut the video of `clip` (`on_copy`): its points are in the file now, and an open
    /// clip's page is the one the app opened, as after a cut of a clip on this PC.
    pub fn was_cut(&mut self, clip: ClipId) {
        self.drafts.remove(&clip);
        if let Some(session) = self.session.as_mut().filter(|session| session.entry.id == clip) {
            session.range = session.whole();
            self.mode = self.opened_as;
        }
    }

    /// Whether the first frame of the clip at `entry` is held.
    pub fn has_first_frame(&self, entry: &ClipEntry) -> bool {
        self.firsts.has(&FirstKey::of(entry))
    }

    /// First frames held, for the memory walkthroughs.
    pub fn held_first_frames(&self) -> usize {
        self.firsts.held()
    }

    /// The clips a first frame was asked for, whatever came of it.
    pub fn asked_first_frames(&self) -> usize {
        self.firsts.asked()
    }

    /// Whether the stage asked for the window's full screen.
    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen.is_on
    }

    /// Draws the page into `ui`'s rect; toasts of the user's actions go to `toasts`, which the app
    /// draws into [`Shown::toasts`]. With a `painter`, what add-ons add to the clip stands on it.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        toasts: &mut Toasts,
        painter: Option<Painter<'_>>,
    ) -> Shown {
        let ctx = ui.ctx().clone();
        let tick = Tick { pass: ctx.cumulative_pass_nr(), now: ctx.input(|input| input.time) };
        language::follow(self);
        receive::receive(self, &ctx, toasts, tick);
        if let Some(remote) = self.remote.as_mut() {
            remote.poll(&mut self.player);
        }
        self.fullscreen.follow(&ctx);
        self.full.follow(self.fullscreen.is_on);
        let here = match (&painter, self.session.as_mut()) {
            (Some(painter), Some(session)) => self.adds.ask(painter.places, session, self.mode),
            (None, Some(session)) => {
                session.hear(Vec::new());
                adds::Here::default()
            }
            _ => adds::Here::default(),
        };
        self.layers.over = match (&painter, &self.session) {
            (Some(painter), Some(session)) => choice::over(painter.places, session),
            _ => Vec::new(),
        };
        let lanes = Lanes {
            input: self.has_lane(),
            added: u8::try_from(here.lanes.len()).unwrap_or(u8::MAX),
        };
        let places = if self.fullscreen.is_on {
            Places::full_screen(ui.max_rect())
        } else if self.mode == Mode::Viewer {
            Places::overlay(ui.max_rect(), lanes)
        } else {
            Places::laned(ui.max_rect(), lanes)
        };
        if self.session.is_some() {
            self.strip_height = strips::pixel_height(ctx.pixels_per_point());
            act::sync(self);
            act::bounds(self, tick.now);
            act::take_keys(self, &ctx);
            self.draw(ui, &places, tick, (here, painter));
            if let Some(remote) = self.remote.as_mut() {
                remote::show(ui, remote, places.picture, &mut self.player);
            }
            on_copy::show(self, ui, places.picture);
            act::apply(self, &ctx);
            act::ask_to_play(self, &ctx);
            ahead::strips(self);
            self.keep_ahead(tick);
        } else {
            // Lets the player free its GL objects after a close.
            self.player.show(ui, Rect::NOTHING);
        }
        self.fullscreen.send(&ctx);
        Shown { actions: std::mem::take(&mut self.actions), places, toasts: places.toasts }
    }

    /// Takes finished jobs on frames the stage is not drawn (a save that ends after the user left)
    /// and lets the player free its GL objects after a close.
    pub fn poll(&mut self, ui: &mut Ui, toasts: &mut Toasts) -> Vec<EditorAction> {
        let ctx = ui.ctx().clone();
        let tick = Tick { pass: ctx.cumulative_pass_nr(), now: ctx.input(|input| input.time) };
        receive::receive(self, &ctx, toasts, tick);
        if self.session.is_none() {
            self.player.show(ui, Rect::NOTHING);
        }
        self.fullscreen.send(&ctx);
        std::mem::take(&mut self.actions)
    }

    /// The open clip as the stage last wrote or read it.
    pub fn clip(&self) -> Option<&ClipEntry> {
        self.session.as_ref().map(|session| &session.entry)
    }

    pub fn player(&self) -> &Player {
        &self.player
    }

    /// The add-on's panel the user chose beside the player, by its add-on and its own name, for the
    /// app to keep; `None` is the clip's details.
    pub fn panel(&self) -> Option<&(String, String)> {
        self.adds.panel.as_ref()
    }

    /// The panel the app kept.
    pub fn set_panel(&mut self, panel: Option<(String, String)>) {
        self.adds.panel = panel;
    }

    /// Where the user put the layers of add-ons over the picture, by add-on and contribution, for
    /// the app to keep.
    pub fn layer_places(&self) -> &BTreeMap<(String, String), Place> {
        &self.layers.places
    }

    /// The places the app kept.
    pub fn set_layer_places(&mut self, places: BTreeMap<(String, String), Place>) {
        self.layers.places = places;
    }

    /// The start frame's and the end frame's presentation times as Trim holds them.
    pub fn trim(&self) -> Option<(TimeSpan, TimeSpan)> {
        self.session.as_ref().map(|session| (session.range.start(), session.range.end()))
    }

    /// The file's counted frames, once the count arrived.
    pub fn frame_count(&self) -> Option<usize> {
        let session = self.session.as_ref()?;
        session.is_counted.then(|| session.grid.frames())
    }

    /// Whether Trim holds a start or an end that no save wrote into a file yet.
    pub fn has_unsaved(&self) -> bool {
        self.session.as_ref().is_some_and(Session::has_unsaved)
    }

    /// Whether a new clip or a write is still being written (the app waits for them before it
    /// exits).
    pub fn is_busy(&self) -> bool {
        self.saving.is_some() || self.writes.is_busy()
    }

    /// Whether an export with the overlay runs, of the open clip or of one the user left. The app's
    /// exit does not wait for it: the export ends with the app and leaves no file.
    pub fn is_exporting(&self) -> bool {
        self.exports.is_running()
    }

    /// How far the running export is, 0 to 1; `None` without one or before its first frames.
    pub fn export_progress(&self) -> Option<f32> {
        self.exports.fraction()
    }

    /// Strips held, for the memory walkthroughs.
    pub fn held_strips(&self) -> usize {
        self.strips.held()
    }

    /// Strip cell textures held, for the memory walkthroughs.
    pub fn held_strip_cells(&self) -> usize {
        self.strips.held_cells()
    }

    /// The levels the user set per kind of track, for the app to keep.
    pub fn levels(&self) -> &[TrackLevel] {
        &self.levels
    }

    /// The levels the app kept; they apply to the next clip's tracks.
    pub fn set_levels(&mut self, levels: Vec<TrackLevel>) {
        self.levels = levels;
    }

    /// The listening level, the speed, Snap and Loop as they stand, for the app to keep.
    pub fn playback(&self) -> Playback {
        let Listening { volume, muted } = self.player.listening();
        let speed = self.player.speed();
        let TrimSwitches { snaps, loops } = self.switches;
        Playback { volume, muted, speed, snap: snaps, loops }
    }

    /// The listening level, the speed, Snap and Loop the app kept; they hold for every clip from
    /// now on.
    pub fn set_playback(&mut self, playback: Playback) {
        let Playback { volume, muted, speed, snap, loops } = playback;
        self.player.set_listening(Listening { volume, muted });
        self.player.set_speed(speed);
        self.switches = TrimSwitches { snaps: snap, loops };
    }

    /// The user's opt-in to verdict labels as it stands now (DT-10); it applies from the next save
    /// or delete.
    pub fn set_labels(&mut self, labels: Labels) {
        self.env.labels = labels;
    }

    /// The input overlay's defaults as the settings hold them now (`overlay`, Whose look). A change
    /// the user made here and the app has not been told yet stays.
    pub fn set_overlay_defaults(&mut self, defaults: &OverlaySettings) {
        if self.overlay_told != *defaults {
            self.overlay_told = defaults.clone();
            self.overlay_defaults = defaults.clone();
        }
    }

    /// The layers' switches of the clips without their own, as the settings hold them now. A change
    /// the user made here and the app has not been told yet stays.
    pub fn set_layer_defaults(&mut self, defaults: &LayerSettings) {
        if self.layers_told != *defaults {
            self.layers_told = defaults.clone();
            self.layer_defaults = defaults.clone();
        }
    }

    /// The export presets as the settings hold them now, in menu order: the Export list's entries.
    pub fn set_presets(&mut self, presets: &[ExportPreset]) {
        if self.presets != presets {
            self.presets = presets.to_vec();
        }
    }

    /// The keys the open clip's game records, from `of` (the app's settings for a game); "Edit
    /// layout" marks the keys outside them.
    pub fn set_recorded_keys(&mut self, of: impl FnOnce(&GameId) -> KeySet) {
        self.recorded_keys = self.session.as_ref().map(|session| of(&session.entry.sidecar.game));
    }

    /// The open clip's overlay; `None` for a clip without input data.
    pub fn overlay(&self) -> Option<OverlayShown> {
        overlay::shown(self.session.as_ref()?, &self.overlay_defaults)
    }

    /// Whether the open clip has a lane: it has input data.
    fn has_lane(&self) -> bool {
        self.session.as_ref().is_some_and(|session| session.overlay.is_some())
    }

    /// What the open clip's copies do now, for the Viewer's header; the app sets it every frame
    /// from its add-ons (`head`, The copy's line).
    pub fn set_copy_line(&mut self, line: Option<CopyLine>) {
        if let Some(session) = self.session.as_mut() {
            session.copy_line = line;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn tell_events(&mut self, events: &str) {
        if let Some(session) = self.session.as_mut() {
            events.clone_into(&mut session.events);
            session.details.saved_by =
                crate::logic::words::saved_with(session.entry.sidecar.kind, events);
        }
    }

    /// Leaves the open clip: the points the user set and did not save stay with the stage (module
    /// doc, Points not saved yet), the player closes.
    fn leave(&mut self) {
        overlay::flush(self, true);
        choice::flush(self, true);
        if let Some(session) = self.session.take() {
            self.exports.left(session.entry.id);
            match session.draft().filter(|_| !session.legacy) {
                Some(draft) => {
                    self.drafts.insert(session.entry.id, draft);
                }
                None => {
                    self.drafts.remove(&session.entry.id);
                }
            }
        }
        self.player.close();
        if let Some(remote) = self.remote.take() {
            remote.close();
        }
    }

    /// Opens the open clip again from `entry`, whose video a cut just replaced: a new session on
    /// the new file with the neighbours, the title and the place of the old one, on the page the
    /// app opened.
    fn reopen(&mut self, entry: ClipEntry) {
        let Some(old) = self.session.take() else { return };
        self.drafts.remove(&entry.id);
        self.opens += 1;
        self.player.open(&entry.video_path);
        jobs::facts(entry.id, &entry.video_path, (&self.env.spawner, &self.done));
        let now = self.env.clock.wall_now();
        let offset = self.env.utc_offset_minutes;
        let session = Session::new((entry, old.title, old.place_at), old.neighbours, now, offset);
        self.session = Some(session);
        overlay::attach(self);
        self.mode = self.opened_as;
        self.full.switched();
        ahead::strips(self);
    }

    /// Lets go of the strips and first frames of clips that are no longer the open one or its
    /// neighbours.
    fn keep_ahead(&mut self, tick: Tick) {
        let Some(session) = &self.session else { return };
        let height = self.strip_height;
        let mut strips = [StripKey::of(&session.entry, height); 3];
        let mut firsts = [FirstKey::of(&session.entry); 3];
        for (slot, neighbour) in session.neighbours.iter().enumerate() {
            if let Some(neighbour) = neighbour {
                strips[slot + 1] = StripKey::of(&neighbour.entry, height);
                firsts[slot + 1] = FirstKey::of(&neighbour.entry);
            }
        }
        self.strips.keep_only(&strips, (tick.pass, tick.now));
        self.firsts.keep_only(&firsts, (tick.pass, tick.now));
    }

    /// Draws the page's parts in reading order (the keyboard's order too); they record what the
    /// user did as intents.
    fn draw(
        &mut self,
        ui: &mut Ui,
        places: &Places,
        tick: Tick,
        (here, mut painter): (adds::Here, Option<Painter<'_>>),
    ) {
        let export_blocker = files::export_blocker(self);
        let list_blocker = presets::blocker(self);
        let is_saving = self.saving.is_some();
        let Some(session) = self.session.as_mut() else { return };
        // The inspector belongs only to the Viewer. Shortcuts that need a control on the
        // details page must reveal it before drawing the picture and handling input there.
        if self.fullscreen.is_on
            || self.mode != Mode::Viewer
            || session.name.wants_focus
            || self.list.asked
        {
            session.looks.close();
            overlay::back_to_details(session);
        }
        let is_over = self.layers.is_over(session, &self.layer_defaults);
        let overlay_export = self.exports.row(session, &self.overlay_defaults, is_over, tick.now);
        self.sliders.clear();
        let mut stage = Stage {
            player: &mut self.player,
            strips: &mut self.strips,
            firsts: &mut self.firsts,
            intents: &mut self.intents,
            sliders: &mut self.sliders,
            tick,
            mode: self.mode,
            session,
            strip_height: self.strip_height,
            is_saving,
            export_blocker,
            overlay_export,
            presets: &self.presets,
            list: &mut self.list,
            list_blocker,
            switches: self.switches,
            is_fullscreen: self.fullscreen.is_on,
            full: &mut self.full,
            overlay_defaults: &mut self.overlay_defaults,
            layer_defaults: &mut self.layer_defaults,
            recorded_keys: self.recorded_keys,
            buffered: self.remote.as_ref().and_then(remote::Remote::buffered),
            on_copy: self.remote.is_some(),
            here,
            panel: &mut self.adds.panel,
            layers: &mut self.layers,
            // Lent anew: the page's borrow is shorter than the app's.
            painter: painter.as_mut().map(|own| Painter {
                places: own.places,
                pictures: &mut *own.pictures,
                parts: &mut *own.parts,
            }),
        };
        if stage.is_fullscreen {
            full::show(ui, &mut stage, places);
        } else if stage.mode == Mode::Viewer {
            viewer::show(ui, &mut stage, places);
        } else {
            parts::panels(ui, places);
            head::trim(ui, &mut stage, places.head);
            video::show(ui, &mut stage, places.picture.shrink(1.0), video::Frame::Panel);
            parts::round_picture(ui, places.picture);
            trim::aside(ui, &mut stage, places.aside);
            strip::show(ui, &mut stage, places.strip, ui_widgets::controls::filmstrip::Look::Panel);
            overlay::lane::show(ui, &mut stage, places.lane);
            lanes::show(ui, &mut stage, places.added);
            trim::controls(ui, &mut stage, places.controls);
        }
        dialog::show(ui, &mut stage);
    }
}

/// What the parts of one frame borrow from the editor.
struct Stage<'a> {
    session: &'a mut Session,
    player: &'a mut Player,
    strips: &'a mut Strips,
    firsts: &'a mut FirstFrames,
    intents: &'a mut Vec<Intent>,
    /// The sliders drawn this frame.
    sliders: &'a mut Vec<Id>,
    tick: Tick,
    mode: Mode,
    /// The strips' cell height this frame.
    strip_height: u16,
    is_saving: bool,
    /// Why Trim's saves cannot run now.
    export_blocker: Option<&'static str>,
    /// The rows of "Save with overlay"; `None` for a clip nothing can stand over.
    overlay_export: Option<overlay::export::Row>,
    /// The export presets in menu order (`presets`).
    presets: &'a [ExportPreset],
    list: &'a mut presets::List,
    /// Why the Export list cannot run now (`presets::blocker`).
    list_blocker: Option<&'static str>,
    switches: TrimSwitches,
    is_fullscreen: bool,
    /// The full-screen player's state.
    full: &'a mut full::Full,
    overlay_defaults: &'a mut OverlaySettings,
    layer_defaults: &'a mut LayerSettings,
    /// The keys the open clip's game records (`Editor::set_recorded_keys`).
    recorded_keys: Option<KeySet>,
    /// What of a clip only on a copy plays without a fetch (`remote`, What is buffered).
    buffered: Option<Buffered>,
    /// The clip plays from a copy: its stream says what is wrong with it (`remote`).
    on_copy: bool,
    /// The add-ons' lanes and panels of this clip.
    here: adds::Here,
    /// The panel beside the player the user chose ([`adds::Adds::panel`]).
    panel: &'a mut Option<adds::Name>,
    layers: &'a mut layers::Layers,
    /// Draws what add-ons show; `None` where the app has no add-ons.
    painter: Option<Painter<'a>>,
}
