//! The user's settings: the schema, its defaults and its value ranges. `bsp-store` loads and
//! saves it (`settings.json` in the config folder); the recorder applies it; the app edits it.
//!
//! The defaults (`docs/product.md`): AV1, 144 fps, 100 Mbps, a two-minute replay buffer, 120 s
//! clips. Every field has a serde default, so a file from an older version loads; a field that went
//! is ignored and leaves the file with the next save (`auto_clips.merge_window`, replaced by the
//! fight span, the watch and the minimum of kills, so a stored merge window gives way to their
//! defaults; `owner_games`, the games the user added by program file, which went when the Games
//! page lost "Other games"; `general.encoder_backend`, the encoder choice, which went with Media
//! Foundation). A section that changed its meaning is read by the shape of the file: the global
//! auto clip rules of versions 1 and 2 load into today's choices per game ([`AutoClipSettings`]).
//! [`Settings::normalized`] clamps hand-edited values into their ranges instead of failing (rule
//! `desktop`: a corrupt file must not stop the app).
//!
//! - [`AutoClipSettings`] (module `auto_clips`): per game what the user changed of its auto
//!   clip rules, and the rule table a game's choices and its declared event kinds resolve to
//!   ([`RuleTable`]).
//! - [`LibrarySettings`] (module `library`): the library's choices (best clip big, hover
//!   preview, sort, tile size).
//! - [`PerGameSettings`] (module `per_game`): each game's own recording and audio values over
//!   the all-games ones, and the settings a game runs on ([`Settings::for_game`]). The section is
//!   new in a file of version 2 and moves no version: nothing reads the number to tell shapes
//!   apart, and a file without the section is today's file with no game in the list.
//! - [`SharpRegions`] (module `regions`): the parts of the picture a game encodes sharper.
//!   A file without the field has none.
//! - [`ChangeClass`] (module `change`): what a change of a game's recording and audio settings
//!   does to that game while it runs.
//! - [`AddonSettings`] (`crate::addon`): the add-ons' switches, all off in every file
//!   without the section. An add-on's own settings are not here: it keeps them itself.
//! - [`OverlaySettings`] (module `overlay`): the input overlay's defaults for all games and per
//!   game. A file without the section has the defaults. Whether input is
//!   recorded, which keys and whether their press depth, are recording values
//!   ([`RecordingSettings::input`], [`RecordingSettings::input_depth`]).
//! - [`ExportSettings`] (module `export`): the export presets, the Exports folder and whether
//!   Explorer opens on it. A file without the section loads the shipped three.

mod auto_clips;
mod change;
mod export;
mod gpu;
mod library;
mod overlay;
mod per_game;
mod recording;
mod regions;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::addon::AddonSettings;
use crate::clip::VideoCodec;
use crate::clip::overlay::KeySet;
use crate::control::PlaybackSupport;
use crate::game::{GameId, ModeDef};
use crate::time::TimeSpan;
use crate::units::{Bitrate, ByteSize};

pub use auto_clips::{
    AutoClipSettings, EventChoice, LEAST_COUNT, RuleChoices, RuleTable, Streak, Target,
    version_2_target,
};
pub use change::{ChangeClass, change_class};
pub use export::{
    BITRATE_RANGE, CONTAINER, ClipFacts, DEFAULT_FOLDER_NAME, ExportPreset, ExportSettings,
    FIT_SHARE_PERCENT, LADDER, Limit, MAX_NAME_CHARS, MAX_PRESETS, Picture, Plan, PresetId,
    RateCap, SIZE_RANGE, SOUND_BITRATES, Sound, Step, TooLong, export_file_name, file_safe, plan,
};
pub use export::{Columns, Lowered, Recode, TRACK_BITRATE, Taken, Template, clip_facts, columns};
pub use gpu::GpuChoice;
pub use library::{HoverPreview, LibrarySettings, LibrarySort, TileSize};
pub use overlay::OverlaySettings;
pub use per_game::{AudioOverrides, GameField, GameOverrides, PerGameSettings, RecordingOverrides};
pub use recording::RatePreset;
pub use regions::{
    MAX_SHARP_REGIONS, MIN_REGION_SIDE, REGION_UNIT, SharpRegion, SharpRegions, Sharpness,
};

/// 3: the auto clip settings hold per game only what the user changed, keyed by the ids of
/// the kinds a game declares ([`AutoClipSettings`]). An app of version 2 would read
/// such a file as one without choices, so the number moved.
pub const SETTINGS_VERSION: u32 = 3;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    /// The recording settings of every game without its own value (`per_game`).
    pub recording: RecordingSettings,
    /// The audio settings of every game without its own value (`per_game`).
    pub audio: AudioSettings,
    /// Each listed game's own recording and audio values.
    pub per_game: PerGameSettings,
    pub hotkeys: HotkeySettings,
    pub storage: StorageSettings,
    pub auto_clips: AutoClipSettings,
    pub integrations: IntegrationSettings,
    pub general: GeneralSettings,
    pub library: LibrarySettings,
    /// How the input overlay of a clip without its own looks.
    #[serde(deserialize_with = "crate::clip::overlay::read_or_default")]
    pub overlay: OverlaySettings,
    /// What the app's player found its hardware decoder to play in 4:4:4, per GPU and driver
    /// version. Not a choice of the user's and on no settings page: the app measures it
    /// and keeps it here because the recorder reads this file and never asks the decoder itself
    /// (the question costs a CUDA context). A session reads it when it starts; a new answer
    /// changes nothing that runs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub playback: Vec<PlaybackSupport>,
    /// The add-ons' switches, by id; every add-on is off by default.
    pub addons: AddonSettings,
    /// The export presets, the Exports folder and "Open the folder"; the shipped three
    /// in a file without the section or with one this build cannot read.
    #[serde(deserialize_with = "crate::clip::overlay::read_or_default")]
    pub export: ExportSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            recording: RecordingSettings::default(),
            audio: AudioSettings::default(),
            per_game: PerGameSettings::default(),
            hotkeys: HotkeySettings::default(),
            storage: StorageSettings::default(),
            auto_clips: AutoClipSettings::default(),
            integrations: IntegrationSettings::default(),
            general: GeneralSettings::default(),
            library: LibrarySettings::default(),
            overlay: OverlaySettings::default(),
            playback: Vec::new(),
            addons: AddonSettings::default(),
            export: ExportSettings::default(),
        }
    }
}

impl Settings {
    /// The settings with every value clamped into its range: the all-games values, each game's
    /// own values against the values it runs on (module `per_game`, Ranges), each game's own
    /// fight span within the replay buffer it runs with.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.recording = self.recording.normalized();
        self.audio = self.audio.normalized();
        self.per_game = std::mem::take(&mut self.per_game).normalized(&self.recording, &self.audio);
        let (recording, per_game) = (&self.recording, &self.per_game);
        let span_top = |game: &GameId| {
            TimeSpan::from_secs(120).min(per_game.recording(game, recording).replay_buffer)
        };
        self.auto_clips = std::mem::take(&mut self.auto_clips).normalized(span_top);
        if self.integrations.gsi_port < 1024 {
            self.integrations.gsi_port = IntegrationSettings::default().gsi_port;
        }
        // A game whose choices are all back at their defaults keeps no entry.
        self.integrations.games.retain(|_, choices| !choices.is_empty());
        self.addons = std::mem::take(&mut self.addons).normalized();
        self.overlay = std::mem::take(&mut self.overlay).normalized();
        self.export = std::mem::take(&mut self.export).normalized();
        self.version = SETTINGS_VERSION;
        self
    }

    /// The settings `game` runs on: its own recording and audio values over the all-games ones
    /// (module `per_game`), clamped into their ranges. Every other section is the same, so the
    /// pipeline uses the result as it uses the settings of a game without an entry.
    #[must_use]
    pub fn for_game(&self, game: &GameId) -> Self {
        let recording = self.recording_for(game);
        let audio = self.per_game.audio(game, &self.audio);
        Self { recording, audio, ..self.clone() }
    }

    /// The recording settings `game` runs on: [`Settings::for_game`] without the copy of the
    /// other sections.
    pub fn recording_for(&self, game: &GameId) -> RecordingSettings {
        self.per_game.recording(game, &self.recording)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputResolution {
    /// The game window's size.
    #[default]
    Native,
    /// Scaled to this height, keeping the aspect ratio (1080, 1440, 2160).
    Height(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateControl {
    /// A named quality: a constant bitrate that follows the picture's size and frame rate,
    /// resolved where the encoder knows them ([`RatePreset`]).
    Preset(RatePreset),
    /// Constant bitrate target.
    Bitrate(Bitrate),
    /// Constant quality (NVENC CQ, 1 best to 51 worst), at most
    /// [`RecordingSettings::QUALITY_CEILING`] on NVENC.
    Quality(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureSource {
    /// The game's window.
    #[default]
    GameWindow,
    /// The monitor the game is on.
    Monitor,
}

/// Where the replay buffer keeps its packets. SSD mode is offered, and runs, only when the
/// drive of its file is an SSD; `Ssd` on another drive runs as `Memory`. `Ssd` is the default,
/// also for settings stored before the choice existed: it leaves the RAM to the game, and the
/// end-to-end check showed no cost on the recording path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BufferStorage {
    /// Every packet in RAM: the budget is RAM.
    Memory,
    /// The closed blocks in a file on the SSD; RAM holds the newest block and a few more.
    #[default]
    Ssd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "one switch per on/off row of the page")]
pub struct RecordingSettings {
    pub codec: VideoCodec,
    pub frame_rate: u32,
    pub resolution: OutputResolution,
    pub rate_control: RateControl,
    pub replay_buffer: TimeSpan,
    /// The replay buffer starts with the game; the hotkey toggles it.
    pub buffer_with_game: bool,
    pub buffer_storage: BufferStorage,
    pub clip_length: TimeSpan,
    pub short_clip_length: TimeSpan,
    pub hdr: bool,
    /// Record a chroma sample per pixel (4:4:4) instead of one per four. A wish: the
    /// session records it only with a codec this GPU both encodes and hardware-decodes in 4:4:4
    /// ([`crate::control::PlaybackSupport::offered`]), and 4:2:0 otherwise.
    pub full_chroma: bool,
    pub capture: CaptureSource,
    /// Record the mouse cursor.
    pub cursor: bool,
    /// The parts of the picture that get more of the bitrate; none by default.
    pub sharp_regions: SharpRegions,
    /// Record the mouse's movement and the keys of [`RecordingSettings::input_keys`] beside the
    /// video, only while the game is in front; on by default. A session reads it when it
    /// starts.
    pub input: bool,
    /// The capture set: the only keys whose presses are ever stored, by position. The
    /// 26 left-hand game keys by default; an empty set records the mouse alone.
    pub input_keys: KeySet,
    /// Record how far each key of the capture set is pressed, on a keyboard with analog keys;
    /// on by default, since it does nothing without such a keyboard. It needs
    /// [`RecordingSettings::input`] and a capture set that is not empty. A session reads it when
    /// it starts.
    pub input_depth: bool,
}

impl Default for RecordingSettings {
    fn default() -> Self {
        Self {
            codec: VideoCodec::Av1,
            frame_rate: 144,
            resolution: OutputResolution::Native,
            rate_control: RateControl::Preset(RatePreset::Balanced),
            replay_buffer: TimeSpan::from_secs(120),
            buffer_with_game: true,
            buffer_storage: BufferStorage::default(),
            clip_length: TimeSpan::from_secs(120),
            short_clip_length: TimeSpan::from_secs(30),
            hdr: false,
            full_chroma: false,
            capture: CaptureSource::GameWindow,
            cursor: false,
            sharp_regions: SharpRegions::NONE,
            input: true,
            input_keys: KeySet::LEFT_HAND,
            input_depth: true,
        }
    }
}

/// Which tracks are recorded; each is its own track in the file (product: Audio). The game's
/// process tree always, so it has no field; the other apps and the microphone only when the
/// user turns them on. A file without one of the fields reads it as the default, a
/// stored value stays as it is; the `game` field of older files is ignored and goes on the next
/// save.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    /// Everything else the PC plays (voice chat, music): off by default.
    pub system: bool,
    /// Off by default.
    pub microphone: bool,
    /// The endpoint id of the microphone; `None` is the default capture device of the
    /// communications role (the headset mic voice apps use).
    pub microphone_device: Option<String>,
    /// AAC-LC per track, 96 to 192 kbps: the rates the Media Foundation encoder documents.
    /// The engine picks the nearest one.
    pub bitrate: Bitrate,
}

impl AudioSettings {
    /// The settings with the bitrate clamped into its range.
    fn normalized(mut self) -> Self {
        self.bitrate = self.bitrate.clamp(Bitrate::from_kbps(96), Bitrate::from_kbps(192));
        self
    }
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            system: false,
            microphone: false,
            microphone_device: None,
            bitrate: Bitrate::from_kbps(192),
        }
    }
}

/// Modifier keys as bits: `CTRL | SHIFT`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const NONE: Self = Self(0);
    pub const CTRL: Self = Self(1);
    pub const ALT: Self = Self(2);
    pub const SHIFT: Self = Self(4);
    pub const WIN: Self = Self(8);

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & 0x0f)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Middle,
    /// Mouse button 4 (back).
    X1,
    /// Mouse button 5 (forward).
    X2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyInput {
    /// A Windows virtual-key code (`VK_F8` = 0x77).
    Key(u16),
    Mouse(MouseButton),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hotkey {
    pub modifiers: Modifiers,
    pub input: HotkeyInput,
}

impl Hotkey {
    pub const fn key(modifiers: Modifiers, vk: u16) -> Self {
        Self { modifiers, input: HotkeyInput::Key(vk) }
    }

    /// "Ctrl+Shift+F8", "Mouse 4": the key in running text and tooltips.
    pub fn label(self) -> String {
        self.joined("+")
    }

    /// "Ctrl + Shift + F8", "Mouse 4": the words of a key cap.
    pub fn cap_label(self) -> String {
        self.joined(" + ")
    }

    /// The modifiers and the input, `plus` between them.
    fn joined(self, plus: &str) -> String {
        let mut out = String::new();
        for (bit, name) in [
            (Modifiers::CTRL, "Ctrl"),
            (Modifiers::ALT, "Alt"),
            (Modifiers::SHIFT, "Shift"),
            (Modifiers::WIN, "Win"),
        ] {
            if self.modifiers.contains(bit) && bit != Modifiers::NONE {
                out.push_str(name);
                out.push_str(plus);
            }
        }
        match self.input {
            HotkeyInput::Key(vk) => out.push_str(&vk_name(vk)),
            HotkeyInput::Mouse(MouseButton::Middle) => out.push_str("Middle\u{a0}mouse"),
            HotkeyInput::Mouse(MouseButton::X1) => out.push_str("Mouse\u{a0}4"),
            HotkeyInput::Mouse(MouseButton::X2) => out.push_str("Mouse\u{a0}5"),
        }
        out
    }
}

/// The key-cap name of a Windows virtual-key code. A name of two words holds them together with
/// a non-breaking space: a key cap is one thing to its reader, so a wrapped line never splits it.
pub fn vk_name(vk: u16) -> String {
    let named = match vk {
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x13 => "Pause",
        0x14 => "Caps\u{a0}Lock",
        0x1B => "Esc",
        0x20 => "Space",
        0x21 => "Page\u{a0}Up",
        0x22 => "Page\u{a0}Down",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x2C => "Print\u{a0}Screen",
        0x2D => "Insert",
        0x2E => "Delete",
        0x6A => "Num\u{a0}*",
        0x6B => "Num\u{a0}+",
        0x6D => "Num\u{a0}-",
        0x6E => "Num\u{a0}.",
        0x6F => "Num\u{a0}/",
        0x90 => "Num\u{a0}Lock",
        0x91 => "Scroll\u{a0}Lock",
        0xC0 => "`",
        0xBD => "-",
        0xBB => "=",
        0xDB => "[",
        0xDD => "]",
        0xDC => "\\",
        0xBA => ";",
        0xDE => "'",
        0xBC => ",",
        0xBE => ".",
        0xBF => "/",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_owned();
    }
    match vk {
        0x30..=0x39 | 0x41..=0x5A => {
            char::from_u32(u32::from(vk)).map_or_else(String::new, String::from)
        }
        0x60..=0x69 => format!("Num\u{a0}{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => format!("Key\u{a0}0x{vk:02X}"),
    }
}

/// The actions a hotkey can trigger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyAction {
    SaveClip,
    SaveShortClip,
    ToggleReplayBuffer,
    ToggleRecording,
    Bookmark,
}

impl HotkeyAction {
    pub const ALL: [Self; 5] = [
        Self::SaveClip,
        Self::SaveShortClip,
        Self::Bookmark,
        Self::ToggleRecording,
        Self::ToggleReplayBuffer,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::SaveClip => "Save clip",
            Self::SaveShortClip => "Save short clip",
            Self::ToggleReplayBuffer => "Replay buffer on/off",
            Self::ToggleRecording => "Start/stop recording",
            Self::Bookmark => "Bookmark",
        }
    }
}

/// One binding per action; `None` leaves the action without a hotkey.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeySettings {
    pub bindings: BTreeMap<HotkeyAction, Option<Hotkey>>,
}

impl HotkeySettings {
    pub fn binding(&self, action: HotkeyAction) -> Option<Hotkey> {
        self.bindings.get(&action).copied().flatten()
    }
}

impl Default for HotkeySettings {
    fn default() -> Self {
        const VK_F7: u16 = 0x76;
        const VK_F8: u16 = 0x77;
        const VK_F9: u16 = 0x78;
        let bindings = BTreeMap::from([
            (HotkeyAction::SaveClip, Some(Hotkey::key(Modifiers::NONE, VK_F8))),
            (HotkeyAction::SaveShortClip, Some(Hotkey::key(Modifiers::SHIFT, VK_F8))),
            (HotkeyAction::Bookmark, Some(Hotkey::key(Modifiers::NONE, VK_F7))),
            (HotkeyAction::ToggleRecording, Some(Hotkey::key(Modifiers::NONE, VK_F9))),
            (HotkeyAction::ToggleReplayBuffer, Some(Hotkey::key(Modifiers::CTRL, VK_F9))),
        ]);
        Self { bindings }
    }
}

/// Storage budgets per kind; favourites and manual clips are never removed automatically
/// (rule `desktop`, Clip library).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageSettings {
    /// `None` is `%USERPROFILE%\Videos\Backspin`.
    pub clips_folder: Option<PathBuf>,
    pub auto_clip_budget: ByteSize,
    pub recording_budget: ByteSize,
    /// Auto clips and recordings older than this many days are deleted for good.
    pub max_age_days: Option<u32>,
}

impl Default for StorageSettings {
    fn default() -> Self {
        Self {
            clips_folder: None,
            auto_clip_budget: ByteSize::from_gib(100),
            recording_budget: ByteSize::from_gib(300),
            max_age_days: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IntegrationSettings {
    /// The games whose push integration the user installed (`GameSource::LocalApiPush`): the
    /// recorder keeps each one's config file in its folder while it is listed and
    /// removes the file once the user removed it (rule `anticheat`, AC-04).
    pub installed: BTreeSet<GameId>,
    /// The loopback port of the listener every push integration posts to (rule `desktop`,
    /// Network).
    pub gsi_port: u16,
    /// Each game's own choices; a game without an entry keeps every default.
    pub games: BTreeMap<GameId, GameChoices>,
}

impl Default for IntegrationSettings {
    fn default() -> Self {
        Self { installed: BTreeSet::new(), gsi_port: 52_317, games: BTreeMap::new() }
    }
}

impl IntegrationSettings {
    /// Whether a match of `game` in `mode` makes auto clips; a mode without a switch always
    /// follows its default (`ModeDef::switch`), whatever a file holds for it.
    pub fn auto_clips_in(&self, game: &GameId, mode: &ModeDef) -> bool {
        let stored = self.games.get(game).and_then(|choices| choices.modes.get(mode.key));
        stored.filter(|_| mode.switch).copied().unwrap_or(mode.on_by_default)
    }

    /// Sets whether `mode` of `game` makes auto clips; a value equal to the default drops the
    /// entry, and a mode without a switch keeps none.
    pub fn set_auto_clips_in(&mut self, game: &GameId, mode: &ModeDef, on: bool) {
        let choices = self.games.entry(game.clone()).or_default();
        if on == mode.on_by_default || !mode.switch {
            choices.modes.remove(mode.key);
        } else {
            choices.modes.insert(mode.key.to_owned(), on);
        }
        if choices.is_empty() {
            self.games.remove(game);
        }
    }

    /// The HUD language the user chose for `game` (a `HudLanguage::code` of its integration
    /// crate); `None` is the game's first shipped language.
    pub fn language(&self, game: &GameId) -> Option<&str> {
        self.games.get(game).and_then(|choices| choices.language.as_deref())
    }

    /// Sets the HUD language of `game`; `None` goes back to the game's first shipped language.
    pub fn set_language(&mut self, game: &GameId, code: Option<&str>) {
        let choices = self.games.entry(game.clone()).or_default();
        choices.language = code.map(str::to_owned);
        if choices.is_empty() {
            self.games.remove(game);
        }
    }

    /// Whether the match report of `game` runs (`GameSource::MatchReport`): the user's switch,
    /// else `by_default`, the game's own default (`bsp_integration::ReportDef::on_by_default`).
    pub fn report_on(&self, game: &GameId, by_default: bool) -> bool {
        self.games.get(game).and_then(|choices| choices.report).unwrap_or(by_default)
    }

    /// Switches the match report of `game`, whose default is `by_default`; the default keeps no
    /// entry.
    pub fn set_report(&mut self, game: &GameId, on: bool, by_default: bool) {
        let choices = self.games.entry(game.clone()).or_default();
        choices.report = (on != by_default).then_some(on);
        if choices.is_empty() {
            self.games.remove(game);
        }
    }
}

/// One game's choices beside its auto clip rules: the match modes that make auto clips
/// (`game::ModeDef`, CS2's) and the HUD language of its screen rules. Manual clips, bookmarks
/// and the replay buffer work in every mode.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameChoices {
    /// Per mode key, the user's switch where it differs from the mode's default
    /// (`ModeDef::on_by_default`); a mode without an entry follows its default.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub modes: BTreeMap<String, bool>,
    /// The HUD language's code; `None` is the game's first shipped language.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The switch of the game's match report (`GameSource::MatchReport`); `None` is the game's
    /// default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<bool>,
}

impl GameChoices {
    /// Whether every choice is at its default.
    pub fn is_empty(&self) -> bool {
        self.modes.is_empty() && self.language.is_none() && self.report.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Dark,
    Light,
    System,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    pub start_with_windows: bool,
    /// The short sound after a saved clip (the only feedback while a game runs).
    pub clip_sound: bool,
    /// The chosen GPU; `None` is the GPU that renders the game. Its vendor alone decides the
    /// encoder (no choice).
    #[serde(alias = "gpu_luid")]
    pub gpu: Option<GpuChoice>,
    pub theme: Theme,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self { start_with_windows: false, clip_sound: true, gpu: None, theme: Theme::Dark }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::GameId;

    #[test]
    fn empty_and_partial_files_load_with_defaults() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, Settings::default());
        let s: Settings = serde_json::from_str(r#"{"recording":{"frame_rate":240}}"#).unwrap();
        assert_eq!(s.recording.frame_rate, 240);
        assert_eq!(s.recording.clip_length, TimeSpan::from_secs(120));
        // Settings stored before the choice existed get the default, SSD mode.
        assert_eq!(s.recording.buffer_storage, BufferStorage::Ssd);
        let s: Settings =
            serde_json::from_str(r#"{"recording":{"buffer_storage":"memory"}}"#).unwrap();
        assert_eq!(s.recording.buffer_storage, BufferStorage::Memory);
    }

    #[test]
    fn normalized_clamps_hand_edited_values() {
        let mut s = Settings::default();
        s.recording.frame_rate = 1000;
        s.recording.replay_buffer = TimeSpan::from_secs(5);
        s.recording.clip_length = TimeSpan::from_secs(600);
        s.recording.rate_control = RateControl::Quality(0);
        s.integrations.gsi_port = 80;
        s.audio.bitrate = Bitrate::from_kbps(320);
        let n = s.normalized();
        assert_eq!(n.audio.bitrate, Bitrate::from_kbps(192));
        assert_eq!(n.recording.frame_rate, 240);
        assert_eq!(n.recording.replay_buffer, TimeSpan::from_secs(15));
        assert_eq!(n.recording.clip_length, TimeSpan::from_secs(15));
        assert_eq!(n.recording.rate_control, RateControl::Quality(1));
        assert_eq!(n.integrations.gsi_port, 52_317);
    }

    /// The merge window went; a file that holds one loads the shipped fight span and
    /// watch and keeps the rest it stores, and the field leaves the file with the next save.
    #[test]
    fn a_stored_merge_window_gives_way_to_the_new_grouping_defaults() {
        let old = r#"{"auto_clips":{"merge_window":50000000,"cooldown":100000000}}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        let rules = s.auto_clips.rules_for(&GameId::new("cs2"), &[]);
        assert_eq!(rules.fight_span, TimeSpan::from_secs(90));
        assert_eq!(rules.watch, TimeSpan::from_secs(30));
        assert_eq!(rules.cooldown, TimeSpan::from_secs(10), "the rest as stored");
        let saved = serde_json::to_string(&s.normalized()).unwrap();
        assert!(!saved.contains("merge_window"), "{saved}");
    }

    /// The encoder choice went. A file that names one (as older builds wrote it) loads with the
    /// rest it stores, and the field leaves the file with the next save: `Settings` ignores fields
    /// it does not know.
    #[test]
    fn a_stored_encoder_choice_is_ignored_and_leaves_the_file() {
        let old = r#"{"general":{"gpu_luid":7,"encoder_backend":"media_foundation"}}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(s.general.gpu, Some(7.into()), "the rest as stored");
        let saved = serde_json::to_string(&s).unwrap();
        assert!(!saved.contains("encoder_backend"), "{saved}");
    }

    /// A game's stored grouping values and seconds stay in their ranges, its fight span within
    /// the replay buffer the game runs with; an entry that holds no choice leaves the file.
    #[test]
    fn a_games_stored_values_stay_in_their_ranges() {
        let (cs2, finals) = (GameId::new("cs2"), GameId::new("the-finals"));
        let wild = EventChoice {
            pre_roll: Some(TimeSpan::from_secs(500)),
            post_roll: Some(TimeSpan::from_secs(-1)),
            least: Some(99),
            ..EventChoice::default()
        };
        let own = RuleChoices {
            events: [("kill".to_owned(), wild), ("death".to_owned(), EventChoice::default())]
                .into(),
            fight_span: Some(TimeSpan::from_secs(600)),
            watch: Some(TimeSpan::from_secs(-5)),
            cooldown: Some(TimeSpan::from_secs(9999)),
            daily_budget: None,
        };
        let mut s = Settings::default();
        s.auto_clips.games.insert(cs2.clone(), own);
        s.auto_clips.games.insert(finals.clone(), RuleChoices::default());
        let n = s.clone().normalized();
        let stored = &n.auto_clips.games[&cs2];
        assert_eq!(stored.fight_span, Some(TimeSpan::from_secs(120)));
        assert_eq!(stored.watch, Some(TimeSpan::ZERO));
        assert_eq!(stored.cooldown, Some(TimeSpan::from_secs(600)));
        let kill = &stored.events["kill"];
        let rolls = (Some(TimeSpan::from_secs(120)), Some(TimeSpan::ZERO));
        assert_eq!((kill.pre_roll, kill.post_roll, kill.least), (rolls.0, rolls.1, Some(30)));
        assert!(!stored.events.contains_key("death"), "a kind without a choice goes");
        assert!(!n.auto_clips.has_own_rules(&finals), "an entry without a choice goes");
        s.recording.replay_buffer = TimeSpan::from_secs(45);
        let n = s.normalized();
        let span = n.auto_clips.games[&cs2].fight_span;
        assert_eq!(span, Some(TimeSpan::from_secs(45)), "within the buffer");
    }

    #[test]
    fn hotkeys_read_like_key_caps() {
        let h = Hotkey::key(Modifiers::CTRL.union(Modifiers::SHIFT), 0x77);
        assert_eq!(h.label(), "Ctrl+Shift+F8");
        assert_eq!(h.cap_label(), "Ctrl + Shift + F8", "a cap spaces its plus (`SetKeys`)");
        assert_eq!(Hotkey::key(Modifiers::NONE, 0x76).cap_label(), "F7");
        assert_eq!(
            Hotkey { modifiers: Modifiers::NONE, input: HotkeyInput::Mouse(MouseButton::X1) }
                .label(),
            "Mouse\u{a0}4"
        );
        assert_eq!(vk_name(0x41), "A");
        assert_eq!(vk_name(0x63), "Num\u{a0}3");
        assert_eq!(vk_name(0xFF), "Key\u{a0}0xFF");
        let paging = Hotkey::key(Modifiers::CTRL, 0x21);
        assert_eq!(paging.label(), "Ctrl+Page\u{a0}Up", "two words stay on one line");
    }

    /// Two modes of a game: one with a switch, off by default, and one without.
    const CASUAL: ModeDef = ModeDef {
        key: "casual",
        label: "Casual",
        in_a_match: "Casual",
        on_by_default: false,
        switch: true,
    };
    const OTHER: ModeDef = ModeDef {
        key: "other",
        label: "Other modes",
        in_a_match: "this mode",
        on_by_default: true,
        switch: false,
    };

    /// A file without choices loads the defaults and keeps every other value the user set.
    #[test]
    fn a_file_without_game_choices_loads_their_defaults_and_keeps_the_rest() {
        let old = r#"{"integrations":{"installed":["cs2"],"gsi_port":50000},
                      "recording":{"frame_rate":240},"auto_clips":{"min_kills":3}}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        let cs2 = GameId::new("cs2");
        assert_eq!(s.integrations.installed, BTreeSet::from([cs2.clone()]));
        assert_eq!(s.integrations.gsi_port, 50_000);
        let tiers = s.auto_clips.games[&cs2].events["multi_kill"].tiers.as_deref();
        assert_eq!((s.recording.frame_rate, tiers), (240, Some(&[3, 4, 5][..])));
        assert!(s.integrations.games.is_empty());
        assert!(!s.integrations.auto_clips_in(&cs2, &CASUAL));
        assert!(s.integrations.auto_clips_in(&cs2, &OTHER));
        assert_eq!(s.integrations.language(&cs2), None);
    }

    #[test]
    fn a_choice_is_stored_only_while_it_differs_from_the_default() {
        let (cs2, finals) = (GameId::new("cs2"), GameId::new("the-finals"));
        let mut s = IntegrationSettings::default();
        s.set_auto_clips_in(&cs2, &CASUAL, true);
        s.set_language(&finals, Some("de"));
        assert!(s.auto_clips_in(&cs2, &CASUAL));
        assert!(!s.auto_clips_in(&finals, &CASUAL), "per game");
        assert_eq!(s.language(&finals), Some("de"));
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(
            json,
            r#"{"installed":[],"gsi_port":52317,"games":{"cs2":{"modes":{"casual":true}},"the-finals":{"language":"de"}}}"#
        );
        assert_eq!(serde_json::from_str::<IntegrationSettings>(&json).unwrap(), s);
        s.set_auto_clips_in(&cs2, &CASUAL, false);
        s.set_language(&finals, None);
        assert_eq!(s, IntegrationSettings::default(), "no empty entries left");
    }

    /// The match report's switch: a file without it loads as the game's default, and only a
    /// choice against that default is stored.
    #[test]
    fn settings_without_a_report_choice_load_as_the_default_and_the_choice_round_trips() {
        let game = GameId::new("valorant");
        let old = r#"{"integrations":{"games":{"valorant":{"language":"de"}}}}"#;
        let mut s: Settings = serde_json::from_str(old).unwrap();
        assert!(!s.integrations.report_on(&game, false), "no choice is an off default");
        assert!(s.integrations.report_on(&game, true), "no choice is an on default");
        s.integrations.set_report(&game, true, false);
        assert!(s.integrations.report_on(&game, false));
        let json = serde_json::to_string(&s.integrations).unwrap();
        assert!(json.contains(r#""valorant":{"language":"de","report":true}"#), "{json}");
        let read: IntegrationSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(read, s.integrations);
        s.integrations.set_report(&game, false, false);
        s.integrations.set_language(&game, None);
        assert_eq!(s.integrations, IntegrationSettings::default(), "the default keeps no entry");
        s.integrations.set_report(&game, false, true);
        assert!(!s.integrations.report_on(&game, true), "off against an on default is stored");
    }

    /// A user's choice holds whatever the game's default: a file of the time VALORANT's report
    /// was on by default keeps a user's "off", and a "true" stays on after the default fell.
    #[test]
    fn a_stored_report_choice_wins_over_the_default() {
        let game = GameId::new("valorant");
        for (choice, on) in [("false", false), ("true", true)] {
            let json =
                format!(r#"{{"integrations":{{"games":{{"valorant":{{"report":{choice}}}}}}}}}"#);
            let s: Settings = serde_json::from_str(&json).unwrap();
            for by_default in [false, true] {
                assert_eq!(
                    s.integrations.report_on(&game, by_default),
                    on,
                    "{choice} {by_default}"
                );
            }
        }
    }

    /// A mode the game names without a switch makes auto clips as its default says, and no
    /// choice for it hides in the file.
    #[test]
    fn a_mode_without_a_switch_follows_its_default_and_keeps_no_hidden_choice() {
        let cs2 = GameId::new("cs2");
        let mut s = IntegrationSettings::default();
        s.set_auto_clips_in(&cs2, &OTHER, false);
        assert!(s.auto_clips_in(&cs2, &OTHER), "no switch to turn it off");
        assert_eq!(s, IntegrationSettings::default(), "nothing stored");
        let file = r#"{"integrations":{"games":{"cs2":{"modes":{"other":false}},"x":{}}}}"#;
        let s: Settings = serde_json::from_str(file).unwrap();
        assert!(s.integrations.auto_clips_in(&cs2, &OTHER), "a hand-edited choice is ignored");
        let games = s.normalized().integrations.games;
        assert_eq!(games.keys().map(GameId::as_str).collect::<Vec<_>>(), ["cs2"], "x is empty");
    }

    #[test]
    fn a_file_without_the_library_choices_shows_the_best_clip_big_and_previews_moments() {
        let s: Settings = serde_json::from_str(r#"{"general":{"clip_sound":false}}"#).unwrap();
        assert_eq!(s.library, LibrarySettings::default());
        assert!(s.library.best_clip_big);
        assert_eq!(s.library.hover_preview, HoverPreview::Moments);
        assert_eq!(s.library.sort, LibrarySort::NewestFirst);
        let json = r#"{"library":{"hover_preview":"whole_clip","sort":"oldest_first"}}"#;
        let s: Settings = serde_json::from_str(json).unwrap();
        assert_eq!(s.library.hover_preview, HoverPreview::WholeClip);
        assert_eq!((s.library.best_clip_big, s.library.sort), (true, LibrarySort::OldestFirst));
        assert_eq!(s.library.tile_size, TileSize::Medium, "an older file keeps today's wall");
        let s: Settings = serde_json::from_str(r#"{"library":{"tile_size":"largest"}}"#).unwrap();
        assert_eq!(s.library.tile_size, TileSize::Largest);
    }

    /// The wall's keys step the size one at a time and stop at the ends.
    #[test]
    fn the_tile_size_steps_and_stops_at_its_ends() {
        assert_eq!(TileSize::Medium.stepped(1), TileSize::Large);
        assert_eq!(TileSize::Medium.stepped(-2), TileSize::Smallest);
        assert_eq!(TileSize::Large.stepped(5), TileSize::Largest);
        assert_eq!(TileSize::Small.stepped(-3), TileSize::Smallest);
        assert_eq!(TileSize::Small.stepped(0), TileSize::Small);
        let labels = TileSize::ALL.map(TileSize::label);
        assert_eq!(labels, ["Smallest", "Small", "Medium", "Large", "Largest"]);
    }

    #[test]
    fn settings_round_trip() {
        let mut s = Settings::default();
        s.auto_clips.edit(&GameId::new("cs2"), &[], |rules| {
            rules.cooldown = TimeSpan::from_secs(30);
        });
        s.library.hover_preview = HoverPreview::Off;
        s.library.tile_size = TileSize::Small;
        let json = serde_json::to_string_pretty(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
    }
}
