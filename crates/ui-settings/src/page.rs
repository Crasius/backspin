//! [`SettingsPage`]: the working copy of the settings, its save, its messages and the API the
//! app shell calls (crate doc).

mod addons;
pub(crate) mod encoder;
mod fixes;
mod held;
mod input;
mod kinds;
mod library;
mod nav;
mod notice;
pub mod quick;
mod saved;
mod wire;

pub use self::addons::{AddonKey, GamePart};
pub use self::addons::{MoveAsked, MoveLine, MovePlan, MoveRun, Moving};
pub use self::addons::{Place, PlaceAsked, PlaceFix, PlaceState, PlaceTone, Standing};
pub use self::kinds::{Action, Looks, Page, Section, Setup};
use self::wire::Wire;
use bsp_i18n::Kept;

use bsp_ipc::{Command, IpcError, Notice};
use bsp_model::control::{DeviceInfo, GpuInfo, MicLevel};
use bsp_model::game::{DetectedGame, GameId, GameIntegration};
use bsp_model::settings::{
    AudioSettings, GameField, Hotkey, OverlaySettings, RecordingSettings, Settings,
};
use bsp_model::units::FrameSize;
use bsp_store::AppPaths;
use bsp_store::games_file;
use bsp_store::library::view::GameUsage;
use egui::{Context, Ui};
use ui_base::platform::{PickExe, PickFolder, PickPicture};

use crate::activity::{ActivityLog, Level};
use crate::drive::SsdCheck;
use crate::free::{FreeSpaceReader, StorageUse};
use crate::game_settings::GameSettings;
use crate::link::RecorderLink;
use crate::logic::backdrop::{Backdrops, LibraryClip};
use crate::logic::fields::{Field, FieldMessage, Messages};
use crate::logic::games::is_offered;
use crate::logic::integrations::ModeOffNews;
use crate::logic::lists::Choices;
use crate::logic::live::Live;
use crate::playback::PlaybackCheck;
use crate::save::{Saver, When};
use crate::texts::{Inputs, Sheet, Texts};
use crate::ui::View;
use crate::ui::art::Art;
use crate::ui::bind::backdrop::Loader;

/// How often the Audio page renews the microphone meter's lease, in seconds
/// (`bsp_ipc::Command::MeterMicrophone`: the recorder's lease is 3 s).
pub const METER_RENEWAL: f64 = 1.0;

/// The monitor size the sizes per hour assume until the window knows its own (2560 x 1440, the
/// picture the presets were measured on).
pub const SCREEN: FrameSize = FrameSize::new(2560, 1440);

/// The settings page's state.
pub struct SettingsPage {
    pub(crate) draft: Settings,
    pub(crate) paths: AppPaths,
    pub(crate) messages: Messages,
    pub(crate) activity: ActivityLog,
    pub(crate) texts: Texts,
    pub(crate) view: View,
    /// Change's folder picker ([`Setup::pick_folder`]).
    pub(crate) pick_folder: PickFolder,
    /// Add a game's program picker ([`Setup::pick_exe`]).
    pub(crate) pick_exe: PickExe,
    /// A game's own picture's picker ([`Setup::pick_picture`]).
    pub(crate) pick_picture: PickPicture,
    /// The running games, what changes do to them and the restart that waits (`logic::live`).
    pub(crate) live: Live,
    /// The open game page's settings and words (`texts::Sheet`), kept while the page shows.
    sheet: Option<Sheet>,
    /// True while a game page draws its Recording or Audio rows: the rows read and edit the
    /// sheet, and a commit makes the changed fields the game's own ([`Self::in_game`]).
    is_scoped: bool,
    /// The games the recorder found without a profile, as it last listed them (crate doc,
    /// Detected games): the gallery names a listed one by them, Add a game offers the others, and
    /// the shell names a game by them.
    detected_games: Vec<DetectedGame>,
    /// Counts the lists that came in.
    detected_revision: u64,
    devices: Option<Vec<DeviceInfo>>,
    gpus: Option<Vec<GpuInfo>>,
    /// The size of the monitor the window is on, in pixels: the game's picture for "Same as the
    /// game" in the sizes per hour (`logic::lists::quality`, The picture); [`SCREEN`] until the
    /// window knows it.
    screen: FrameSize,
    usage: Option<StorageUse>,
    /// What each game integration does now, as the recorder last told; `None` without a recorder.
    integrations: Option<Vec<GameIntegration>>,
    /// Counts the changes of `integrations`.
    integrations_revision: u64,
    /// The matches whose mode-off sentence the activity log holds.
    mode_off_news: ModeOffNews,
    saver: Saver,
    revision: u64,
    /// The control the user set last: where a failed save or apply shows.
    last_field: Option<Field>,
    /// The game whose page that control was on; `None` on the pages of all games.
    last_game: Option<GameId>,
    wire: Wire,
    /// A notice changed the settings to save (a game that stopped ends a hold, the recorder
    /// added a game): the next [`Self::poll`] schedules the write, which needs the frame's time.
    save_wanted: bool,
    action: Option<Action>,
    /// The microphone's last level from the recorder's meter (`Notice::MicLevel`), for the Audio
    /// page's level bar; `None` until a level came.
    mic_level: Option<MicLevel>,
    /// When the page last asked for the meter (`Command::MeterMicrophone`), in egui's time.
    metered_at: Option<f64>,
    /// The games' pictures: the user's own, the Steam folder's and the programs' icons.
    pub(crate) art: Art,
    /// What each HUD game is set to, for the line under its banner (`crate::game_settings`).
    pub(crate) game_settings: GameSettings,
    /// The library's clips and the overlay page's backdrops (`crate::ui::bind::backdrop`).
    pub(crate) backdrop: Loader,
    /// The clips folder's drive's free space, for Storage.
    pub(crate) free: FreeSpaceReader,
    /// Whether the replay buffer's drive is an SSD, for its "Keep it in" row (`crate::drive`).
    pub(crate) ssd: SsdCheck,
    /// What the player's hardware decoder plays in 4:4:4, for the 4:4:4 row
    /// (`crate::playback`).
    playback: PlaybackCheck,
    /// The build, the licences and the notices About shows (`crate::about`).
    pub(crate) about: crate::About,
    pub(crate) utc_offset_minutes: i32,
    pub(crate) keyboards: input::Keyboards,
    /// The places off this PC that keep copies of the clips (`addons`).
    pub(crate) places: addons::Places,
    pub(crate) looks: Looks,
    /// The add-ons' parts of games' pages ([`Self::set_game_parts`]).
    pub(crate) parts: Vec<GamePart>,
    pub(crate) part_at: Option<(GameId, usize, egui::Rect)>,
    /// The add-ons' keys ([`Self::set_addon_keys`]).
    pub(crate) addon_keys: addons::AddonKeys,
}

impl SettingsPage {
    #[expect(clippy::too_many_lines, reason = "one line for each field")]
    pub fn new(setup: Setup) -> Self {
        let Setup {
            paths,
            load,
            clock,
            spawner,
            utc_offset_minutes,
            pick_folder,
            pick_exe,
            pick_picture,
            steam,
            about,
            free_space,
            buffer_drive,
            playback,
            frames,
            backdrops,
        } = setup;
        let draft = load.settings;
        let paths = paths.with_storage(&draft.storage);
        let mut activity = ActivityLog::new(clock, utc_offset_minutes);
        if let Some(note) = &load.note {
            activity.push(Level::Warning, crate::activity::load_note(note, &paths));
        }
        let detected_games = games_file::read(&paths);
        let texts = Texts::build(&Inputs {
            settings: &draft,
            devices: None,
            gpus: None,
            screen: SCREEN,
            integrations: None,
            paths: &paths,
            running: None,
            detected: &detected_games,
        });
        let mut messages = Messages::default();
        messages.derive(&draft, None, None);
        let game_settings = GameSettings::new(paths.local_dir(), steam.clone(), spawner.clone());
        let art = Art::new(steam, paths.clone(), spawner.clone());
        Self {
            view: View::new(&draft, spawner.clone()),
            pick_folder,
            pick_exe,
            pick_picture,
            live: Live::new(&draft),
            sheet: None,
            is_scoped: false,
            draft,
            paths,
            messages,
            activity,
            texts,
            detected_games,
            detected_revision: 0,
            devices: None,
            gpus: None,
            screen: SCREEN,
            usage: None,
            integrations: None,
            integrations_revision: 0,
            mode_off_news: ModeOffNews::default(),
            art,
            game_settings,
            backdrop: Loader::new(frames, spawner.clone(), backdrops),
            free: FreeSpaceReader::new(free_space, spawner.clone()),
            ssd: SsdCheck::new(buffer_drive, spawner.clone()),
            playback: PlaybackCheck::new(playback, spawner.clone()),
            saver: Saver::new(spawner),
            revision: 0,
            last_field: None,
            last_game: None,
            wire: Wire { lists_wanted: true, outbox: Vec::new(), is_online: false },
            save_wanted: false,
            mic_level: None,
            metered_at: None,
            action: None,
            about,
            utc_offset_minutes,
            keyboards: input::Keyboards::default(),
            places: addons::Places::default(),
            looks: Looks::default(),
            parts: Vec::new(),
            part_at: None,
            addon_keys: addons::AddonKeys::default(),
        }
    }

    /// Draws `page` into `ui` (the area beside the sidebar), or what the sidebar's search `query`
    /// finds on every page while it holds a word, and runs [`Self::poll`]. While Audio shows, it
    /// renews the microphone meter's lease every [`METER_RENEWAL`] seconds. The action the user
    /// asked of the shell this frame, if any.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        page: Page,
        query: &str,
        link: &dyn RecorderLink,
    ) -> Option<Action> {
        input::ask_keyboards(self, page);
        self.take_screen(ui.ctx());
        self.poll(ui.ctx(), link);
        let now = ui.input(|input| input.time);
        if page == Page::Audio && query.trim().is_empty() {
            self.renew_meter(ui.ctx(), link, now);
        } else {
            self.metered_at = None;
        }
        if page == Page::Storage {
            self.free.want(ui.ctx(), self.paths.clips_dir(), now);
        }
        crate::ui::page(ui, self, page, query, now);
        self.action.take()
    }

    /// Opens the folder picker in `start`, for what the shell asks beside the settings.
    pub fn pick_folder(
        &self,
        start: &std::path::Path,
        ctx: &Context,
    ) -> std::sync::mpsc::Receiver<ui_base::platform::PickedFolder> {
        (self.pick_folder)(start, ctx)
    }

    /// The parts add-ons have on games' pages, each a tab of its own beside the game's.
    pub fn set_game_parts(&mut self, parts: Vec<GamePart>) {
        self.parts = parts;
    }

    /// The part whose tab [`Self::show`] left empty for the shell this frame: the game, the place
    /// in the list the shell gave, and where the part goes.
    pub fn shown_part(&mut self) -> Option<(GameId, usize, egui::Rect)> {
        self.part_at.take()
    }

    /// What add-ons do by a key, for the page Keys.
    pub fn set_addon_keys(&mut self, keys: Vec<AddonKey>) {
        self.addon_keys.all = keys;
    }

    /// The row whose key the user changed since the last call, with the new one or none.
    pub fn take_addon_key(&mut self) -> Option<(String, Option<Hotkey>)> {
        self.addon_keys.asked.take()
    }

    /// Takes the size of the monitor the window is on, when egui knows it and it changed.
    fn take_screen(&mut self, ctx: &Context) {
        let Some(points) = ctx.input(|input| input.viewport().monitor_size) else { return };
        // The display scale and the app's own zoom: egui divides by both.
        let scale = ctx.pixels_per_point();
        let screen = FrameSize::new(pixels(points.x * scale), pixels(points.y * scale));
        if screen != self.screen && screen.width > 0 && screen.height > 0 {
            self.screen = screen;
            self.refresh();
        }
    }

    /// Asks the recorder to measure the chosen microphone when the last ask is
    /// [`METER_RENEWAL`] old: the recorder's meter runs for its lease (3 s) after each.
    fn renew_meter(&mut self, ctx: &Context, link: &dyn RecorderLink, now: f64) {
        let due = self.metered_at.is_none_or(|at| now - at >= METER_RENEWAL);
        if due {
            let device = self.draft.audio.microphone_device.clone();
            // A failed send asks again in the next renewal; the bar keeps its last level.
            let _sent = link.send(&Command::MeterMicrophone { device });
            self.metered_at = Some(now);
        }
        let wait = self.metered_at.map_or(METER_RENEWAL, |at| METER_RENEWAL - (now - at));
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.max(0.0)));
    }

    /// The pages whose rows the search `query` finds, in the sidebar's order (all of them while
    /// it is empty).
    pub fn finds(&self, query: &str) -> Vec<Page> {
        crate::ui::search::pages(self, query)
    }

    /// The shell opened `page` from the sidebar or the history: Games shows its gallery, and the
    /// notes of what a change does to the running game start over.
    pub fn arrive(&mut self, page: Page) {
        nav::arrive(self, page);
    }

    /// The user's Back (Alt+Left, Mouse 4) while `page` shows with the search's `query`: a page
    /// drawn in `page`'s place, which is no history entry, goes first (`nav::back`). False when
    /// nothing stands over `page`: the shell's history moves.
    pub fn back(&mut self, page: Page, query: &str) -> bool {
        nav::back(self, page, query)
    }

    /// Finishes a save and asks the recorder for its lists. The shell calls it every frame, also
    /// while another page shows, so a change reaches the recorder after the user left the page.
    pub fn poll(&mut self, ctx: &Context, link: &dyn RecorderLink) {
        crate::language::follow(self);
        if self.wire.lists_wanted {
            let lists = [
                Command::ListAudioDevices,
                Command::ListGpus,
                Command::ListDetectedGames,
                Command::ListIntegrations,
            ];
            // A failed send asks again in the next frame the app draws; no frame is requested.
            self.wire.lists_wanted = !lists.iter().all(|command| link.send(command).is_ok());
        }
        self.send_queued(link);
        if std::mem::take(&mut self.save_wanted) {
            self.saver.schedule(When::Now, ctx.input(|input| input.time));
        }
        self.free.take();
        self.view.export.folder.take();
        self.ssd.poll(&self.paths);
        if let Some(answer) = self.playback.poll(&self.draft, self.gpus.as_deref()) {
            // One answer per GPU: a new driver's replaces the old one's.
            self.draft.playback.retain(|known| known.gpu != answer.gpu);
            self.draft.playback.push(answer);
            self.revision += 1;
            // No field of a game: it holds nothing back and restarts nothing (`logic::live`).
            self.live.changed(&self.draft);
            self.saver.schedule(When::Now, ctx.input(|input| input.time));
        }
        if let Some(outcome) = self.saver.poll(ctx, (&self.paths, self.live.to_write()), link) {
            saved::tell(outcome, self.last_field, &mut self.messages, &mut self.activity);
        }
    }

    /// Scrolls the group that holds `section` into view the next time its page shows
    /// (`OpenSettings(section)` from another page); the page the shell opens for it.
    pub fn open(&mut self, section: Section) -> Page {
        nav::open(self, section)
    }

    /// Asks the recorder for its lists again (after it reconnected), Add a game's too.
    pub fn request_lists(&mut self) {
        self.keyboards.ask_again();
        self.wire.lists_wanted = true;
        self.wire.outbox.extend(self.view.add.look_again());
    }

    /// The recorder's link dropped: what it told of the integrations and of a running game no
    /// longer holds, and a program file it was asked to add stays unanswered.
    pub fn recorder_gone(&mut self) {
        self.wire.is_online = false;
        self.keyboards = input::Keyboards::default();
        self.view.add.unanswered();
        if self.integrations.take().is_some() {
            self.integrations_revision += 1;
        }
        self.set_running(Vec::new());
        self.refresh();
    }

    /// A notice from the recorder (the shell forwards every one).
    pub fn on_notice(&mut self, notice: &Notice) {
        notice::take(self, notice);
    }

    /// The recorder's status names `games` as the ones whose replay buffers a restart would
    /// empty, the one that holds the capture first (`logic::live`, The games), or none.
    fn set_running(&mut self, games: Vec<GameId>) {
        let Some(saves) = self.live.set_running(games, &self.draft) else {
            return;
        };
        // A game that left ends its part of the hold: what waited only for it is saved.
        self.save_wanted |= saves;
        self.refresh();
    }

    /// Sends what the pages queued; a program file the recorder did not get fails its dialog.
    fn send_queued(&mut self, link: &dyn RecorderLink) {
        for command in std::mem::take(&mut self.wire.outbox) {
            let Err(error) = link.send(&command) else {
                continue;
            };
            if matches!(error, IpcError::Disconnected) {
                self.wire.is_online = false;
            }
            if matches!(command, Command::AddGame { .. }) {
                self.view.add.failed(crate::ui::games::add::NOT_SENT);
            }
        }
    }

    /// Queues `command` for the recorder; the next [`Self::poll`] sends it.
    pub(crate) fn send_later(&mut self, ctx: &Context, command: Command) {
        self.wire.outbox.push(command);
        ctx.request_repaint();
    }

    /// Whether the recorder answered since the link last dropped.
    pub(crate) const fn is_online(&self) -> bool {
        self.wire.is_online
    }

    /// The sheet of the game whose rows the page draws right now ([`Self::in_game`]).
    fn scoped(&self) -> Option<&Sheet> {
        self.sheet.as_ref().filter(|_| self.is_scoped)
    }

    /// The game whose rows the page draws right now ([`Self::in_game`]).
    pub(crate) fn scope(&self) -> Option<&GameId> {
        self.scoped().map(|sheet| &sheet.game)
    }

    /// Draws with the Recording and Audio rows bound to the game whose page shows
    /// ([`Self::show_game`]): they read its effective settings, and a commit makes the fields it
    /// changed the game's own.
    pub(crate) fn in_game<R>(&mut self, draw: impl FnOnce(&mut Self) -> R) -> R {
        self.is_scoped = self.sheet.is_some();
        let drawn = draw(self);
        self.is_scoped = false;
        drawn
    }

    /// The page of `game` shows this frame: its sheet is there.
    pub(crate) fn show_game(&mut self, game: &GameId) {
        if self.sheet.as_ref().is_none_or(|sheet| sheet.game != *game) {
            self.sheet = Some(self.sheet_of(game));
        }
    }

    /// `game`'s sheet on the draft, the devices and the GPUs.
    fn sheet_of(&self, game: &GameId) -> Sheet {
        let inputs = (self.devices.as_deref(), self.gpus.as_deref(), self.screen);
        Sheet::build(&self.draft, game, inputs)
    }

    /// The recording settings the rows show: the game's in its scope, else the defaults.
    pub(crate) fn recording(&self) -> &RecordingSettings {
        self.scoped().map_or(&self.draft.recording, |sheet| &sheet.settings.recording)
    }

    pub(crate) fn recording_mut(&mut self) -> &mut RecordingSettings {
        match &mut self.sheet {
            Some(sheet) if self.is_scoped => &mut sheet.settings.recording,
            _ => &mut self.draft.recording,
        }
    }

    /// The audio settings the rows show: the game's in its scope, else the defaults.
    pub(crate) fn audio(&self) -> &AudioSettings {
        self.scoped().map_or(&self.draft.audio, |sheet| &sheet.settings.audio)
    }

    pub(crate) fn audio_mut(&mut self) -> &mut AudioSettings {
        match &mut self.sheet {
            Some(sheet) if self.is_scoped => &mut sheet.settings.audio,
            _ => &mut self.draft.audio,
        }
    }

    /// The rate row's label ("Bitrate" or "Quality level") and its hint, an hour of play's size,
    /// as the shown settings have them.
    pub(crate) fn rate_words(&self) -> (&'static str, &str) {
        self.scoped().map_or((self.texts.rate_label, &self.texts.rate_hint), |sheet| {
            (sheet.rate_label, &sheet.rate_hint)
        })
    }

    /// The microphone list with the shown settings' device chosen.
    pub(crate) fn microphones(&self) -> &Choices {
        self.scoped().map_or(&self.texts.microphones, |sheet| &sheet.microphones)
    }

    /// The games the recorder has seen, for Add a game.
    pub(crate) fn seen_games(&self) -> &[DetectedGame] {
        &self.detected_games
    }

    /// `field` of `game` follows the defaults again; `row` is its control.
    pub(crate) fn reset_own(&mut self, game: &GameId, field: GameField, row: Field, now: f64) {
        self.draft.per_game.reset(game, field);
        // The sheet still holds the own value; the commit takes nothing from it.
        self.sheet = None;
        self.commit(row, When::Now, now);
        self.last_game = Some(game.clone());
    }

    /// Apply: the restart that waited is saved (`logic::live`).
    pub(crate) fn apply_held(&mut self, now: f64) {
        held::apply(self, now);
    }

    /// Undo: the page shows the saved values again (`logic::live`).
    pub(crate) fn undo_held(&mut self) {
        held::undo(self);
    }

    /// The editor's "Applies to" changed the input overlay of a game or of all games.
    pub fn set_overlay(&mut self, overlay: OverlaySettings, now: f64) {
        input::set_overlay(self, overlay, now);
    }

    /// The Viewer changed which layers stand over the clips of a game or of all games.
    pub fn set_layers(&mut self, layers: bsp_model::settings::LayerSettings, now: f64) {
        input::set_layers(self, layers, now);
    }

    /// The wall's Ctrl+wheel or Ctrl+Plus/Minus chose its tile size: saved at once.
    pub fn set_tile_size(&mut self, size: bsp_model::settings::TileSize, now: f64) {
        library::set_tile_size(self, size, now);
    }

    /// Switches add-on `id` on or off; saved at once.
    pub fn set_addon(&mut self, id: bsp_model::addon::AddonId, enabled: bool, now: f64) {
        addons::set(self, id, enabled, now);
    }

    /// The places off this PC as they are now, in the list's order.
    pub fn set_places(&mut self, places: Vec<Place>) {
        self.places.all = places;
    }

    /// The looks of add-ons as they are now.
    pub fn set_looks(&mut self, looks: Looks) {
        self.looks = looks;
    }

    /// The move of clips as it is now; `None` takes its card away.
    pub fn set_moving(&mut self, moving: Option<Moving>) {
        self.places.set_moving(moving);
    }

    /// The microphone's last level the recorder's meter sent, if any came.
    pub fn mic_level(&self) -> Option<MicLevel> {
        self.mic_level
    }

    /// What the clips use on disk (`bsp_store::library::view::storage_by_game`).
    pub fn set_usage(&mut self, games: &[GameUsage]) {
        self.usage = Some(StorageUse::from_games(games));
        self.refresh();
    }

    /// The library's clips, whenever they changed (`library`).
    pub fn set_clips(&mut self, clips: Vec<LibraryClip>) {
        library::set(self, clips);
    }

    /// The overlay page's backdrop of each scope, for the app to keep in its UI state
    /// (`crate::logic::backdrop`, The choice).
    pub fn backdrops(&self) -> &Backdrops {
        &self.backdrop.chosen
    }

    /// Adds a background event to the activity log.
    pub fn log(&mut self, level: Level, said: impl Into<Kept>) {
        self.activity.push(level, said);
    }

    /// The settings as the page shows them (normalized; saved or about to be).
    pub fn settings(&self) -> &Settings {
        &self.draft
    }

    /// Counts the user's changes; the shell compares it to see that the settings changed.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The detected games as the recorder listed them last (`games.json` until it does), with
    /// a count of the lists that came in; the shell names a game by them.
    pub fn detected_games(&self) -> (&[DetectedGame], u64) {
        (&self.detected_games, self.detected_revision)
    }

    /// The game integrations as the recorder listed them last (`None` while it does not run),
    /// with a count of their changes; the shell names the games a health issue affects by them.
    pub fn integrations(&self) -> (Option<&[GameIntegration]>, u64) {
        (self.integrations.as_deref(), self.integrations_revision)
    }

    /// True while a change is not written and applied yet.
    pub fn is_saving(&self) -> bool {
        self.saver.is_busy()
    }

    /// The message beside `field`, if any. A game's own row shows only a save or an apply that
    /// failed after the user set it there: the other messages speak of the defaults' values.
    pub fn message(&self, field: Field) -> Option<&FieldMessage> {
        match self.scope() {
            None => self.messages.get(field),
            Some(game) if self.last_game.as_ref() == Some(game) => self.messages.failed(field),
            Some(_) => None,
        }
    }

    pub fn activity(&self) -> &ActivityLog {
        &self.activity
    }

    /// The user changed `field` in the draft, or in the sheet of the game whose rows show:
    /// normalize, show, save.
    pub(crate) fn commit(&mut self, field: Field, when: When, now: f64) {
        if self.change(field) {
            self.saver.schedule(when, now);
        }
    }

    /// [`Self::commit`] without the save; true when there is something new to save (a change
    /// that waits for Apply is not, `logic::live`).
    fn change(&mut self, field: Field) -> bool {
        let game = self.scope().cloned();
        if let (Some(game), Some(sheet)) = (&game, &self.sheet) {
            // Each field the row's control changed in the sheet becomes the game's own value.
            let before = self.draft.for_game(game);
            for &own in GameField::ALL {
                if is_offered(own) && own.differs(&before, &sheet.settings) {
                    self.draft.per_game.set(game, own, &sheet.settings);
                }
            }
        }
        self.draft = std::mem::take(&mut self.draft).normalized();
        self.revision += 1;
        self.last_field = Some(field);
        self.last_game = game;
        self.messages.changed(field);
        if field == Field::ClipsFolder {
            self.paths = self.paths.clone().with_storage(&self.draft.storage);
        }
        let is_new = self.live.changed(&self.draft);
        self.refresh();
        is_new
    }

    /// Applies the fix of the message beside `field` (`fixes`).
    pub(crate) fn fix(&mut self, field: Field, now: f64) {
        fixes::apply(self, field, now);
    }

    pub(crate) fn request(&mut self, action: Action) {
        self.action = Some(action);
    }

    pub(crate) fn devices(&self) -> Option<&[DeviceInfo]> {
        self.devices.as_deref()
    }

    /// The GPUs as the recorder listed them last; `None` until it did.
    pub fn gpus(&self) -> Option<&[GpuInfo]> {
        self.gpus.as_deref()
    }

    /// The size of the monitor the window is on (`screen`'s field doc).
    pub fn screen(&self) -> FrameSize {
        self.screen
    }

    /// Where the picture `game`'s tile shows came from (the user's own, Steam's or its program's
    /// icon), once it is read; `None` while it loads or when the tile shows the name. Starts no
    /// read: the walkthroughs check what the gallery drew.
    pub fn game_picture(&self, game: &GameId) -> Option<crate::GamePicture> {
        self.art.shown(game, crate::ui::art::Kind::Header)
    }

    /// Where the picture `game`'s banner shows came from, as [`Self::game_picture`].
    pub fn banner_picture(&self, game: &GameId) -> Option<crate::GamePicture> {
        self.art.shown(game, crate::ui::art::Kind::Hero)
    }

    /// Whether a game's picture or settings, the drive's free space or the replay buffer's drive
    /// check the page asked for is still on its way (the shots wait for them).
    pub fn is_loading(&self) -> bool {
        self.art.is_loading()
            || self.game_settings.is_reading()
            || self.backdrop.is_loading()
            || self.free.is_reading()
            || self.ssd.is_checking()
            || self.playback.is_asking()
            || self.view.export.folder.is_busy()
    }

    pub(crate) fn usage(&self) -> Option<&StorageUse> {
        self.usage.as_ref()
    }

    /// The games changed: an add-on that brings one was switched on or off (`bsp_games`).
    pub fn games_changed(&mut self) {
        self.detected_revision += 1;
        self.refresh();
    }

    pub(crate) fn refresh(&mut self) {
        let inputs = Inputs {
            settings: &self.draft,
            devices: self.devices.as_deref(),
            gpus: self.gpus.as_deref(),
            screen: self.screen,
            integrations: self.integrations.as_deref(),
            paths: &self.paths,
            running: self.live.running(),
            detected: &self.detected_games,
        };
        self.texts = Texts::build(&inputs);
        self.messages.derive(&self.draft, self.devices.as_deref(), self.gpus.as_deref());
        // The open game page's sheet follows the draft; a page that closed lets it go.
        self.sheet = self.view.game.as_ref().map(|game| self.sheet_of(game));
    }
}

/// A monitor's side in pixels from egui's points times its scale; a side below 0 is 0.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a monitor's side")]
fn pixels(side: f32) -> u32 {
    side.round().max(0.0) as u32
}
