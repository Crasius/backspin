//! The words the pages show that depend on the settings or the recorder's lists, built when one
//! of them changes and borrowed by every frame (UR-02). Fixed words live in the row table
//! (`ui::table`).
//!
//! **A game's state** reads in three places: its tile in the gallery ("Auto clips on, 6 targets",
//! "Needs a one-time setup", "Auto clips off"), the banner of its page (where its sources run and
//! one chip per source, `logic::integrations::sources`) and, while the recorder reports a problem,
//! both in the problem's words. A push game (CS2, Dota 2) whose auto clips are off and whose
//! integration file is not installed needs the one-time setup: turning its auto clips on installs
//! the file (`bsp_model::game::enable_auto_clips`). The target count counts the rows its page lists
//! that are on (`logic::rules`, The rows): the kinds the game declares. It needs no word from the
//! recorder, so a tile reads the same whether the recorder runs or not.
//!
//! **What a game's integration says of it** (`bsp_integration::Game`) reaches its page as data,
//! never by the game's name (DT-03): the badges of its facts under its banner
//! ([`GameText::facts`]), and its rows with their conditions, which the page builds from the
//! game's declarations
//! (`logic::rules`).
//!
//! **The gallery** lists more than the games with auto clips ([`Tile`], `logic::games`): the game
//! that runs and every game with an entry of its own values join them, and a tile's line says so
//! ("Running now, auto clips on, 6 targets, own settings"); a problem keeps the line to itself.
//! "Own settings" stands for a recording or audio value of the game's own and, for a game with
//! auto clips, for an entry of its own rules (`AutoClipSettings::has_own_rules`): what "Reset
//! to defaults" on its page would take away.
//!
//! **A game's own page** shows the Recording and Audio rows bound to the game ([`Sheet`]): the
//! settings the game runs on, with the words that follow them.

use bsp_i18n::{Language, Text, language, t, text};
use bsp_model::control::{CodecSupport, DeviceInfo, EncodeSupport, EncoderBackend, GpuInfo};
use bsp_model::game::{
    DetectedGame, GameId, GameIntegration, GameProfile, GameSource, ModeDef, auto_clips_on,
};
use bsp_model::settings::{Hotkey, HotkeyAction, RateControl, Settings};
use bsp_model::units::FrameSize;
use bsp_store::AppPaths;

use crate::logic::games::{self as listing, Listed};
use crate::logic::integrations::badges::{self, Badge};
use crate::logic::integrations::report::{self, ReportWords};
use crate::logic::integrations::sources::{self, Sources};
use crate::logic::integrations::{self, Tone};
use crate::logic::lists::quality::Hour;
use crate::logic::lists::{self, Choices};
use crate::logic::rules;

const DEFAULT_MICROPHONE: Text = text!("texts.default_microphone");
const GAME_GPU: Text = text!("texts.game_gpu");

/// What the texts are built from.
pub(crate) struct Inputs<'a> {
    pub settings: &'a Settings,
    pub devices: Option<&'a [DeviceInfo]>,
    pub gpus: Option<&'a [GpuInfo]>,
    /// The size of the monitor the window is on (`SettingsPage::screen`).
    pub screen: FrameSize,
    /// The recorder's integration status (`Notice::Integrations`); `None` until it sent one.
    pub integrations: Option<&'a [GameIntegration]>,
    /// The data folders with the clips folder in use.
    pub paths: &'a AppPaths,
    /// The game the recorder's last status named.
    pub running: Option<&'a GameId>,
    /// The games the recorder has seen without a profile, for their names.
    pub detected: &'a [DetectedGame],
}

/// How a status dot reads (green, grey, and the error red for a problem).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dot {
    On,
    Off,
    Problem,
}

/// One built-in game with auto clips: its tile and its page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GameText {
    pub game: GameProfile,
    pub on: bool,
    /// Off, and a push game whose integration file is not installed (module doc).
    pub needs_setup: bool,
    /// The tile's line.
    pub status: (String, Dot),
    /// How its auto clips are made: the banner's words and chips and the list behind its (i).
    pub sources: Sources,
    /// The recorder's problem with its integration, in the problem's words: the banner says it
    /// in place of where the sources run.
    pub problem: Option<String>,
    /// The banner's button of a push game: "Remove" or "Set up".
    pub banner_button: Option<BannerButton>,
    /// Its match modes with a switch (`integrations::modes`; CS2's, none for most games).
    pub modes: Vec<&'static ModeDef>,
    /// The words of its match report (`logic::integrations::report`; `None` for a game without one).
    pub report: Option<ReportWords>,
    /// The one step it asks of the user in Steam (Dota 2's launch option).
    pub setup: Option<String>,
    /// Whether it sends its events to the port (a push game).
    pub sends_to_port: bool,
    /// The badges of what its integration tells the user about its auto clips
    /// (`bsp_integration::Game::auto_clip_facts`, `logic::integrations::badges::facts`).
    pub facts: Vec<Badge>,
}

/// One game of the gallery (module doc): why it is listed and its tile's line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tile {
    pub game: Listed,
    pub status: (String, Dot),
    /// A game with auto clips that needs its one-time setup ([`GameText::needs_setup`]).
    pub needs_setup: bool,
}

impl Tile {
    /// The line of the game's own page on its Recording and Audio tabs: whether it runs and has
    /// values of its own, without its auto clips.
    pub(crate) fn own_words(&self) -> (String, Dot) {
        let words = listing::status(None, self.game.running, self.game.own > 0);
        (words, if self.game.running { Dot::On } else { Dot::Off })
    }
}

/// A game's own page (module doc): the settings `game` runs on and the words that follow them.
/// The page's rows edit `settings`; a commit makes each changed field the game's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sheet {
    pub game: GameId,
    pub settings: Settings,
    pub rate_label: &'static str,
    pub rate_hint: String,
    pub microphones: Choices,
}

impl Sheet {
    pub(crate) fn build(
        draft: &Settings,
        game: &GameId,
        (devices, gpus, screen): (Option<&[DeviceInfo]>, Option<&[GpuInfo]>, FrameSize),
    ) -> Self {
        let settings = draft.for_game(game);
        let (rate_label, rate_hint) = rate_words(&settings, gpus, screen);
        let microphones = microphones(&settings, devices);
        Self { game: game.clone(), settings, rate_label, rate_hint, microphones }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Texts {
    /// The language they were built in (`page::language`).
    pub language: &'static Language,
    /// The rate row's label and hint: the bitrate's or the quality level's, with an hour of
    /// play's size.
    pub rate_label: &'static str,
    pub rate_hint: String,
    /// Start with the game's hint, naming the replay buffer's key.
    pub buffer_key: String,
    /// Save clip's and Save short clip's hints: what they keep.
    pub save_hint: String,
    pub short_hint: String,
    pub gpus: Choices,
    pub microphones: Choices,
    /// The clips folder in use.
    pub folder: String,
    /// The catalog's games with auto clips, in catalog order.
    pub games: Vec<GameText>,
    /// The gallery's games: those with auto clips, the running one and those with an entry.
    pub tiles: Vec<Tile>,
}

/// The rate row's label and its hint, an hour of play's size on the encoder of `gpus` with the
/// game's picture on `screen` (`logic::lists::quality`, An hour of play).
pub(crate) fn rate_words(
    settings: &Settings,
    gpus: Option<&[GpuInfo]>,
    screen: FrameSize,
) -> (&'static str, String) {
    let label = match settings.recording.rate_control {
        RateControl::Preset(_) | RateControl::Bitrate(_) => t!("rate.bitrate"),
        RateControl::Quality(_) => t!("rate.quality"),
    };
    (label, Hour::of(settings, backend(settings, gpus), screen).sentence())
}

/// The encoder backend that records with `settings` on `gpus`; `None` while no recorder named
/// the GPUs.
pub(crate) fn backend(settings: &Settings, gpus: Option<&[GpuInfo]>) -> Option<EncoderBackend> {
    gpus.and_then(|gpus| crate::logic::fields::encoder_of(settings, gpus)).map(|s| s.backend)
}

impl Texts {
    /// The texts before anything was asked of Windows or the recorder.
    pub(crate) fn first(settings: &Settings, paths: &AppPaths, detected: &[DetectedGame]) -> Self {
        Self::build(&Inputs {
            settings,
            devices: None,
            gpus: None,
            screen: crate::page::SCREEN,
            integrations: None,
            paths,
            running: None,
            detected,
        })
    }

    pub(crate) fn build(inputs: &Inputs<'_>) -> Self {
        let settings = inputs.settings;
        let recording = &settings.recording;
        let key = |action| settings.hotkeys.binding(action).map(Hotkey::label);
        let (rate_label, rate_hint) = rate_words(settings, inputs.gpus, inputs.screen);
        let games = games(inputs);
        let tiles = tiles(inputs, &games);
        Self {
            language: language(),
            rate_label,
            rate_hint,
            buffer_key: key(HotkeyAction::ToggleReplayBuffer).map_or_else(
                || t!("texts.buffer_tray").to_owned(),
                |key| t!("texts.buffer_key", key),
            ),
            save_hint: t!("texts.keeps", span = lists::span_words(recording.clip_length)),
            short_hint: t!("texts.keeps", span = lists::span_words(recording.short_clip_length)),
            gpus: gpus(settings, inputs.gpus),
            microphones: microphones(settings, inputs.devices),
            folder: inputs.paths.clips_dir().display().to_string(),
            games,
            tiles,
        }
    }

    /// The text of the game `id`, if it is one with auto clips.
    pub(crate) fn game(&self, id: &GameId) -> Option<&GameText> {
        self.games.iter().find(|text| text.game.id == *id)
    }

    /// The tile of the game `id`, if the gallery lists it.
    pub(crate) fn tile(&self, id: &GameId) -> Option<&Tile> {
        self.tiles.iter().find(|tile| tile.game.id == *id)
    }

    /// The name of the game `id`; the id itself of one the gallery does not list.
    pub(crate) fn name<'a>(&'a self, id: &'a GameId) -> &'a str {
        self.tile(id).map_or(id.as_str(), |tile| &tile.game.name)
    }
}

/// The gallery's tiles (module doc): `games` are the games with auto clips.
fn tiles(inputs: &Inputs<'_>, games: &[GameText]) -> Vec<Tile> {
    let auto: Vec<(GameId, String)> =
        games.iter().map(|text| (text.game.id.clone(), text.game.name.clone())).collect();
    let catalog = bsp_games::catalog().with_detected(inputs.detected);
    let per_game = &inputs.settings.per_game;
    let auto_clips = &inputs.settings.auto_clips;
    listing::listed(&auto, inputs.running, per_game, |id| catalog.name_of(id).to_owned())
        .into_iter()
        .map(|game| {
            let text = game.auto.and_then(|at| games.get(at));
            let status = match text {
                Some(text) if text.status.1 == Dot::Problem => text.status.clone(),
                _ => {
                    let base = text.map(|text| text.status.0.as_str());
                    let dot = match text {
                        _ if game.running => Dot::On,
                        Some(text) => text.status.1,
                        None => Dot::Off,
                    };
                    // A game without auto clips has no page to reset an entry of rules on.
                    let own_rules = text.is_some() && auto_clips.has_own_rules(&game.id);
                    (listing::status(base, game.running, game.own > 0 || own_rules), dot)
                }
            };
            Tile { status, needs_setup: text.is_some_and(|text| text.needs_setup), game }
        })
        .collect()
}

/// The recorder's status of `game`, if it sent one that names it.
fn entry<'a>(inputs: &Inputs<'a>, game: &GameProfile) -> Option<&'a GameIntegration> {
    inputs.integrations?.iter().find(|entry| entry.game == game.id)
}

/// The catalog's games with sources (`GameText`).
fn games(inputs: &Inputs<'_>) -> Vec<GameText> {
    bsp_games::catalog()
        .games()
        .iter()
        .filter(|game| !game.sources.is_empty())
        .map(|game| text(inputs, game))
        .collect()
}

fn text(inputs: &Inputs<'_>, game: &GameProfile) -> GameText {
    let settings = inputs.settings;
    let on = auto_clips_on(game, settings);
    let entry = entry(inputs, game);
    let installed = settings.integrations.installed.contains(&game.id);
    let sends_to_port = game.has_source(GameSource::LocalApiPush);
    let needs_setup = !on && sends_to_port && !installed;
    let count = rules::on_count(&rules::table(&settings.auto_clips, &game.id));
    let problem = integrations::status(entry, on)
        .filter(|status| status.tone == Tone::Problem)
        .map(|status| (status.words, Dot::Problem));
    let status = problem.clone().unwrap_or_else(|| match (on, needs_setup) {
        (true, _) => (t!("game.on", count), Dot::On),
        (false, true) => (t!("game.needs_setup").to_owned(), Dot::Off),
        (false, false) => (t!("game.off").to_owned(), Dot::Off),
    });
    let integration = bsp_games::by_id(&game.id);
    let report = report::def(&game.id)
        .map(|def| (def.provider, settings.integrations.report_on(&game.id, def.on_by_default)));
    let sources = integration.map_or_else(Sources::default, |integration| {
        Sources::of(&sources::Inputs { game: integration, on, report, installed })
    });
    GameText {
        facts: integration
            .map(|integration| badges::facts(integration.auto_clip_facts))
            .unwrap_or_default(),
        on,
        needs_setup,
        status,
        sources,
        problem: problem.map(|(words, _)| words),
        banner_button: banner_button(sends_to_port, on, installed),
        modes: integrations::modes(game),
        report: report::words(game, settings),
        setup: integrations::setup(game),
        sends_to_port,
        game: game.clone(),
    }
}

/// What the banner's button of a push game says it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BannerButton {
    Remove,
    SetUp,
}

impl BannerButton {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Remove => t!("game.remove"),
            Self::SetUp => t!("game.set_up"),
        }
    }

    /// The label with the game `game`, for a screen reader.
    pub(crate) fn name(self, game: &str) -> String {
        match self {
            Self::Remove => t!("game.remove_name", game),
            Self::SetUp => t!("game.set_up_name", game),
        }
    }
}

/// The banner's button of a push game (`bsp_model::game::enable_auto_clips`): Remove while its
/// file is installed, Set up while it is off and not installed; none for any other game.
const fn banner_button(push: bool, on: bool, installed: bool) -> Option<BannerButton> {
    match (push, on, installed) {
        (true, _, true) => Some(BannerButton::Remove),
        (true, false, false) => Some(BannerButton::SetUp),
        _ => None,
    }
}

/// The microphone list: the Windows default first, named by the default device once the
/// recorder listed it ("Headset (default)").
pub(crate) fn microphones(settings: &Settings, devices: Option<&[DeviceInfo]>) -> Choices {
    let chosen = settings.audio.microphone_device.as_deref();
    let list = devices.unwrap_or_default();
    let default = list.iter().find(|device| device.is_default).map_or_else(
        || DEFAULT_MICROPHONE.get().to_owned(),
        |device| t!("texts.default_device", name = &device.name),
    );
    let mut entries = vec![(default.clone(), "")];
    entries.extend(
        list.iter().filter(|device| !device.is_default).map(|device| (device.name.clone(), "")),
    );
    let others: Vec<&DeviceInfo> = list.iter().filter(|device| !device.is_default).collect();
    let at = chosen.and_then(|id| others.iter().position(|device| device.id == id));
    let is_default =
        chosen.is_some_and(|id| list.iter().any(|device| device.is_default && device.id == id));
    let current = match (chosen, at, devices) {
        (None, ..) => default,
        _ if is_default => default,
        (Some(_), Some(at), _) => {
            others.get(at).map(|device| device.name.clone()).unwrap_or_default()
        }
        (Some(_), None, None) => t!("texts.microphone_chosen").to_owned(),
        (Some(_), None, Some(_)) => t!("texts.microphone_gone").to_owned(),
    };
    let selected = if chosen.is_none() || is_default { Some(0) } else { at.map(|at| at + 1) };
    Choices { current, entries, selected }
}

/// The codecs a GPU's encoder offers, as the GPU list marks them.
fn codecs_mark(encode: EncodeSupport) -> &'static str {
    match (encode.av1, encode.hevc, encode.h264) {
        (CodecSupport::No, CodecSupport::No, CodecSupport::No) => t!("texts.no_encoder"),
        (CodecSupport::No, CodecSupport::No, _) => "H.264",
        (CodecSupport::No, _, CodecSupport::No) => "HEVC",
        (CodecSupport::No, _, _) => "HEVC, H.264",
        (_, CodecSupport::No, CodecSupport::No) => "AV1",
        (_, CodecSupport::No, _) => "AV1, H.264",
        (_, _, CodecSupport::No) => "AV1, HEVC",
        (_, _, _) => "AV1, HEVC, H.264",
    }
}

/// The GPU list: the one running the game first, each GPU marked with the codecs it encodes.
fn gpus(settings: &Settings, gpus: Option<&[GpuInfo]>) -> Choices {
    let chosen = settings.general.gpu.as_ref();
    let list = gpus.unwrap_or_default();
    let mut entries = vec![(GAME_GPU.get().to_owned(), "")];
    entries.extend(list.iter().map(|gpu| (gpu.name.clone(), codecs_mark(gpu.encode))));
    let at = chosen
        .and_then(|choice| choice.position(list.iter().map(|gpu| (gpu.luid, gpu.name.as_str()))));
    let current = match (chosen, at, gpus) {
        (None, ..) => GAME_GPU.get().to_owned(),
        (Some(_), Some(at), _) => list.get(at).map(|gpu| gpu.name.clone()).unwrap_or_default(),
        (Some(_), None, None) => t!("texts.gpu_chosen").to_owned(),
        (Some(_), None, Some(_)) => t!("texts.gpu_gone").to_owned(),
    };
    let selected = if chosen.is_none() { Some(0) } else { at.map(|at| at + 1) };
    Choices { current, entries, selected }
}

#[cfg(test)]
mod tests {
    use bsp_model::game::{GameId, SourceState, SourceStatus};
    use bsp_model::units::ByteSize;

    use super::*;

    fn build(
        settings: &Settings,
        gpus: Option<&[GpuInfo]>,
        integrations: Option<&[GameIntegration]>,
    ) -> Texts {
        let paths = AppPaths::new("C:/config".into(), "C:/local".into(), "D:/Clips".into());
        Texts::build(&Inputs {
            settings,
            devices: None,
            gpus,
            screen: FrameSize::new(2560, 1440),
            integrations,
            paths: &paths,
            running: None,
            detected: &[],
        })
    }

    #[test]
    fn the_gpu_list_marks_the_codecs_and_finds_the_chosen_one() {
        let mut settings = Settings::default();
        let gpus = [
            GpuInfo {
                luid: 1,
                name: "iGPU".to_owned(),
                dedicated_memory: ByteSize::ZERO,
                encode: EncodeSupport::default(),
                is_default: false,
            },
            GpuInfo {
                luid: 2,
                name: "RTX".to_owned(),
                dedicated_memory: ByteSize::from_gib(24),
                encode: EncodeSupport { hevc: CodecSupport::TenBit, ..EncodeSupport::default() },
                is_default: true,
            },
        ];
        let texts = build(&settings, Some(&gpus), None);
        assert_eq!((texts.gpus.current.as_str(), texts.gpus.selected), (GAME_GPU.get(), Some(0)));
        assert_eq!(texts.gpus.entries.get(2), Some(&("RTX".to_owned(), "HEVC")));
        settings.general.gpu = Some(2.into());
        let texts = build(&settings, Some(&gpus), None);
        assert_eq!((texts.gpus.current.as_str(), texts.gpus.selected), ("RTX", Some(2)));
        settings.general.gpu = Some(9.into());
        assert_eq!(build(&settings, Some(&gpus), None).gpus.selected, None, "a GPU that is gone");
    }

    #[test]
    fn a_game_counts_the_rows_that_are_on_and_reads_its_state() {
        let mut settings = Settings::default();
        let cs2 = GameId::new("cs2");
        settings.integrations.installed.insert(cs2.clone());
        // As shipped, before the recorder said anything: the Multi-kill and Clutch rows.
        let texts = build(&settings, None, None);
        let shipped = ("Auto clips on, 2 targets".to_owned(), Dot::On);
        assert_eq!(texts.game(&cs2).unwrap().status, shipped);
        assert_eq!(texts.tile(&cs2).unwrap().status, shipped, "no entry, no mark");
        rules::edit(&mut settings.auto_clips, &cs2, |table| {
            for id in ["headshot", "death"] {
                table.target_mut(id).expect("CS2's target").enabled = true;
            }
        });
        let texts = build(&settings, None, None);
        let game = texts.game(&cs2).unwrap();
        assert_eq!(game.status, ("Auto clips on, 4 targets".to_owned(), Dot::On));
        let tile = texts.tile(&cs2).unwrap();
        assert_eq!(tile.status.0, "Auto clips on, 4 targets, own settings", "its entry");
        let dota = GameId::new("dota-2");
        settings.auto_clips.disabled_games.push(dota.clone());
        let texts = build(&settings, None, None);
        let dota = texts.game(&dota).unwrap();
        assert_eq!((dota.status.0.as_str(), dota.status.1), ("Needs a one-time setup", Dot::Off));
        assert_eq!(dota.banner_button, Some(BannerButton::SetUp));
        let problem = GameIntegration {
            game: cs2.clone(),
            auto_clips: true,
            sources: vec![SourceStatus {
                source: GameSource::LocalApiPush,
                state: SourceState::Problem { reason: "the file is read-only".to_owned() },
                last_event: None,
            }],
        };
        let texts = build(&settings, None, Some(&[problem]));
        assert_eq!(texts.game(&cs2).unwrap().status.1, Dot::Problem);
        assert_eq!(texts.tile(&cs2).unwrap().status.1, Dot::Problem, "the problem alone");
        // Back at the shipped values the entry is gone, and the mark with it.
        settings.auto_clips.reset_rules(&cs2);
        let texts = build(&settings, None, None);
        assert_eq!(texts.tile(&cs2).unwrap().status, shipped);
    }

    /// A game without sources has no auto clips: no text, so its page has no Auto clips tab,
    /// and an entry of rules a file brought along marks nothing on its tile.
    #[test]
    fn a_game_without_sources_has_no_auto_clip_text() {
        let mut settings = Settings::default();
        let fortnite = GameId::new("fortnite");
        rules::edit(&mut settings.auto_clips, &fortnite, |table| {
            table.watch = bsp_model::time::TimeSpan::ZERO;
        });
        assert!(settings.auto_clips.has_own_rules(&fortnite), "a file's entry");
        settings.per_game.add(&fortnite);
        let texts = build(&settings, None, None);
        assert!(texts.game(&fortnite).is_none());
        let tile = texts.tile(&fortnite).expect("its entry lists it");
        assert_eq!(tile.status.0, "Follows the defaults");
    }
}
