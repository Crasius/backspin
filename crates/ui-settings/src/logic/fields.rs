//! Which control a problem belongs to, and the words and the fix it shows there.
//!
//! Four sources put a message beside a control; [`Messages::get`] shows the first that has one:
//! 1. **Input**: a value the page refused before saving it (a taken hotkey, a port below 1024, a
//!    relative folder). It goes when the user sets that control again.
//! 2. **Apply**: the save failed, or the recorder answered `CommandFailed` to `ReloadSettings`. The
//!    recorder does not say which value it could not apply, so the message goes on the control
//!    changed last, and goes when the user sets that control again.
//! 3. **Derived**: what the settings say together with the recorder's lists (two actions on one
//!    hotkey in a hand-edited file, a microphone or GPU that is gone). Rebuilt on every change.
//! 4. **Health**: an issue in the recorder's last status (`GsiPortInUse`, `HotkeyTaken`, …),
//!    replaced by the next status. Setting the control hides it until a status says it still holds.
//!    A silent integration (`IntegrationSilent`) goes on its game's row; its fix, a restart of the
//!    game, is the user's to do, so it carries no button.
//!
//! Every message names its fix, and most carry a button that applies it (rule `ui`, no dead
//! ends).

use std::collections::BTreeMap;

use bsp_model::clip::VideoCodec;
use bsp_model::control::{
    DeviceInfo, EncodeSupport, FullChroma, GpuInfo, NativeRuntime, PlaybackSupport,
};
use bsp_model::game::GameId;
use bsp_model::settings::{GpuChoice, Hotkey, HotkeyAction, Settings};
use bsp_model::stats::{FullChromaBlock, HealthIssue};

use super::hotkeys::{self, Refusal};
use super::limits::next_port;
use super::summary::span_words;

/// A control of the pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Field {
    Codec,
    Resolution,
    FrameRate,
    RateControl,
    Bitrate,
    /// The quality level of constant-quality rate control.
    Quality,
    Hdr,
    /// 4:4:4.
    FullChroma,
    /// Keep the last.
    ReplayBuffer,
    /// Start with the game: the replay buffer starts with it.
    BufferWithGame,
    /// Keep it in: the replay buffer's blocks in RAM or on the SSD.
    BufferStorage,
    ClipLength,
    ShortClipLength,
    Capture,
    Cursor,
    /// Sharper regions: the board's rectangles.
    SharpRegions,
    /// Record input, Keys to record and Record press depth.
    Input,
    InputKeys,
    InputDepth,
    /// The input overlay of a game or of all games (`OverlaySettings`).
    Overlay,
    /// An add-on switched on or off (the app's Add-ons page).
    Addons,
    SystemAudio,
    Microphone,
    MicrophoneDevice,
    AudioBitrate,
    Hotkey(HotkeyAction),
    /// A target of the game page's table, on or off and its seconds, by the id of its kind
    /// (`bsp_model::event::EventDef::id`), so the field stays `Copy`.
    Target(&'static str),
    FightSpan,
    Watch,
    /// The condition of the streak target of this id: its tiers or its least count.
    Condition(&'static str),
    Cooldown,
    DailyLimit,
    /// A game page's head: "Copy rules from", "Reset to defaults" and "Use the defaults again", and
    /// a game the user added to the list.
    GameRules,
    /// The auto clips of a built-in game (its switch, Set up, Remove), by its place in the
    /// gallery.
    GameAutoClips(usize),
    GsiPort,
    /// The push integration of the game with this id, one of the registry's (`bsp_games`;
    /// [`integration_field`]), so the field stays `Copy`.
    Integration(&'static str),
    /// A game's match-mode switches (`IntegrationSettings::auto_clips_in`, CS2's).
    GameModes,
    /// A game's match report switch (`IntegrationSettings::report_on`).
    GameReport,
    ClipsFolder,
    AutoClipBudget,
    RecordingBudget,
    MaxAge,
    StartWithWindows,
    ClipSound,
    Gpu,
    Theme,
    BestClipBig,
    HoverPreview,
    LibrarySort,
    /// The wall's tile size; the library's Ctrl+wheel sets it too.
    TileSize,
    /// The export presets: the list and the chosen preset's rows.
    Export,
    /// The Exports folder and "Open the folder".
    ExportFolder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Something to change; the setting still works.
    Warning,
    /// The setting does not work as it stands.
    Error,
}

/// What a message's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Save and apply the current settings again (UW-06: the current values, not a copy).
    Retry,
    UsePort(u16),
    /// Move the keyboard focus to the hotkey's capture field.
    ChooseKey(HotkeyAction),
    /// Take `hotkey` from `from` for the message's own action.
    TakeKey {
        from: HotkeyAction,
        hotkey: Hotkey,
    },
    ClearKey(HotkeyAction),
    DefaultMicrophone,
    DefaultGpu,
    OpenClipsFolder,
    /// Start the recorder, which the shell does (Add a game without one).
    StartRecorder,
}

/// A message's button: its words and what it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remedy {
    pub label: String,
    pub fix: Fix,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldMessage {
    pub text: String,
    pub tone: Tone,
    pub remedy: Option<Remedy>,
}

impl FieldMessage {
    pub fn warning(text: impl Into<String>) -> Self {
        Self { text: text.into(), tone: Tone::Warning, remedy: None }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self { text: text.into(), tone: Tone::Error, remedy: None }
    }

    #[must_use]
    pub fn with(self, label: impl Into<String>, fix: Fix) -> Self {
        Self { remedy: Some(Remedy { label: label.into(), fix }), ..self }
    }
}

/// The messages beside the page's controls, by source (module doc).
#[derive(Clone, Debug, Default)]
pub struct Messages {
    input: BTreeMap<Field, FieldMessage>,
    apply: BTreeMap<Field, FieldMessage>,
    derived: BTreeMap<Field, FieldMessage>,
    health: BTreeMap<Field, FieldMessage>,
    /// The issues of the last status, to log only the new ones.
    seen: Vec<HealthIssue>,
}

impl Messages {
    pub fn get(&self, field: Field) -> Option<&FieldMessage> {
        [&self.input, &self.apply, &self.derived, &self.health]
            .into_iter()
            .find_map(|messages| messages.get(&field))
    }

    /// The failed save or apply beside `field` alone (source 2): what a game's own row shows,
    /// whose other messages speak of the values of all games.
    pub fn failed(&self, field: Field) -> Option<&FieldMessage> {
        self.apply.get(&field)
    }

    /// The page refused what the user entered in `field`.
    pub fn refuse(&mut self, field: Field, message: FieldMessage) {
        self.input.insert(field, message);
    }

    /// The user entered the value `field` holds already: the refusal of what they typed before
    /// goes.
    pub fn accepted(&mut self, field: Field) {
        self.input.remove(&field);
    }

    /// The user set `field` to a value the page took: its messages go; a health issue that still
    /// holds comes back with the next status.
    pub fn changed(&mut self, field: Field) {
        self.input.remove(&field);
        self.apply.remove(&field);
        self.health.remove(&field);
    }

    /// Saving failed; the message goes on the control changed last.
    pub fn save_failed(&mut self, field: Field, error: &str) {
        let text = format!("The settings could not be saved: {error}.");
        self.apply.insert(field, FieldMessage::error(text).with("Try again", Fix::Retry));
    }

    /// The recorder could not apply the settings; the message goes on the control changed last.
    pub fn apply_failed(&mut self, field: Field, reason: &str) {
        let text = format!("The recorder could not apply this: {reason}");
        self.apply.insert(field, FieldMessage::error(text).with("Try again", Fix::Retry));
    }

    /// Rebuilds the messages that follow from the settings and the recorder's lists (`None`:
    /// not received yet).
    pub fn derive(
        &mut self,
        settings: &Settings,
        devices: Option<&[DeviceInfo]>,
        gpus: Option<&[GpuInfo]>,
    ) {
        self.derived.clear();
        for (action, other) in hotkeys::conflicts(&settings.hotkeys) {
            let other = hotkeys::name(other);
            let text = format!("{other} uses the same key. Choose another one here.");
            let message = FieldMessage::warning(text).with("Clear this key", Fix::ClearKey(action));
            self.derived.insert(Field::Hotkey(action), message);
        }
        if let (Some(id), Some(devices)) = (&settings.audio.microphone_device, devices)
            && !devices.iter().any(|device| &device.id == id)
        {
            let message = FieldMessage::warning(
                "This microphone is not connected, so the microphone track stays silent.",
            )
            .with("Use the default microphone", Fix::DefaultMicrophone);
            self.derived.insert(Field::MicrophoneDevice, message);
        }
        if let (Some(chosen), Some(gpus)) = (&settings.general.gpu, gpus) {
            let message = match chosen_gpu(chosen, gpus) {
                None => Some(FieldMessage::warning(
                    "This GPU was not found, so Backspin uses the game's GPU.",
                )),
                Some(gpu) if gpu.encode.offered().next().is_none() => {
                    Some(FieldMessage::warning("This GPU has no encoder Backspin can record with."))
                }
                Some(_) => None,
            };
            if let Some(message) = message {
                let message = message.with("Use the game's GPU", Fix::DefaultGpu);
                self.derived.insert(Field::Gpu, message);
            }
        }
        let wanted = settings.recording.codec;
        let used = gpus.and_then(|gpus| encoder_of(settings, gpus)).and_then(|e| e.resolve(wanted));
        if let Some(used) = used.filter(|used| *used != wanted) {
            self.derived.insert(Field::Codec, FieldMessage::warning(fallback_words(wanted, used)));
        }
    }

    /// Takes the issues of a recorder status; the sentences of the issues that are new since
    /// the last status, for the activity log.
    pub fn set_health(&mut self, issues: &[HealthIssue], settings: &Settings) -> Vec<String> {
        self.health.clear();
        for issue in issues {
            if let Some((field, message)) = health_message(issue, settings) {
                self.health.insert(field, message);
            }
        }
        let new = issues.iter().filter(|issue| !self.seen.contains(issue)).map(issue_sentence);
        let sentences = new.collect();
        issues.clone_into(&mut self.seen);
        sentences
    }
}

/// The message beside a capture field that refused `hotkey`; the holder is named as its row is
/// (`hotkeys::name`).
pub fn refusal(hotkey: Hotkey, refusal: Refusal) -> FieldMessage {
    let key = hotkey.label();
    match refusal {
        Refusal::Taken { holder } => {
            let name = hotkeys::name(holder);
            FieldMessage::warning(format!("{name} already uses {key}."))
                .with(format!("Move {key} here"), Fix::TakeKey { from: holder, hotkey })
        }
        Refusal::Typing => FieldMessage::warning(format!(
            "{key} alone would fire while you type in a chat. Hold Ctrl or Alt with it."
        )),
    }
}

/// The control an issue belongs to, with its message; `None` for issues of the game or the
/// capture that no setting fixes (they go to the activity log only).
pub fn health_message(issue: &HealthIssue, settings: &Settings) -> Option<(Field, FieldMessage)> {
    match issue {
        HealthIssue::GsiPortInUse { port } => {
            let other = next_port(*port);
            let text = format!(
                "Another program uses port {port}, so your games' integrations cannot reach \
                 Backspin."
            );
            Some((
                Field::GsiPort,
                FieldMessage::error(text).with(format!("Use port {other}"), Fix::UsePort(other)),
            ))
        }
        HealthIssue::HotkeyTaken { action } => {
            let action = hotkeys::named(action)?;
            let key = settings.hotkeys.binding(action).map(Hotkey::label)?;
            let text = format!("Another program already holds {key}, so it does nothing here.");
            let message =
                FieldMessage::error(text).with("Choose another key", Fix::ChooseKey(action));
            Some((Field::Hotkey(action), message))
        }
        HealthIssue::AudioDeviceLost { track } if is_microphone(track) => {
            let message = FieldMessage::error("The microphone stopped working (unplugged?).")
                .with("Use the default microphone", Fix::DefaultMicrophone);
            Some((Field::MicrophoneDevice, message))
        }
        HealthIssue::DiskLow { free } => {
            let text = format!(
                "Only {free} is free on the drive of the clips folder. Free up room or choose a \
                 folder on another drive."
            );
            Some((
                Field::ClipsFolder,
                FieldMessage::error(text).with("Open the clips folder", Fix::OpenClipsFolder),
            ))
        }
        HealthIssue::EncoderFailed { detail } => {
            let text = format!("The encoder of this GPU failed: {detail}");
            let message = FieldMessage::error(text);
            // Without a chosen GPU the recorder already runs on the default one.
            let message = match settings.general.gpu {
                Some(_) => message.with("Use the game's GPU", Fix::DefaultGpu),
                None => message,
            };
            Some((Field::Gpu, message))
        }
        // A note: the recording runs, in the next codec the GPU has.
        HealthIssue::CodecFallback { wanted, used } => {
            Some((Field::Codec, FieldMessage::warning(fallback_words(*wanted, *used))))
        }
        // A note: the recording runs, evenly.
        HealthIssue::SharpRegionsOff { codec } => {
            Some((Field::SharpRegions, FieldMessage::warning(regions_off_words(*codec))))
        }
        // A note: the recording runs, in 4:2:0.
        HealthIssue::FullChromaOff { why } => {
            Some((Field::FullChroma, FieldMessage::warning(full_chroma_off_words(*why))))
        }
        // A note: the recording runs, with every app's sound on the Game track.
        HealthIssue::GameAudioWholeSystem => {
            Some((Field::SystemAudio, FieldMessage::warning(issue_sentence(issue))))
        }
        // A warning: the integration is in place, the game only has to read it.
        HealthIssue::IntegrationSilent { game } => {
            integration_field(game).map(|field| (field, FieldMessage::warning(silent_words(game))))
        }
        // A warning: the clips are safe in the fallback folder, the user only has to act.
        HealthIssue::ClipsFolderUnavailable { fallback, .. } => {
            let text = format!(
                "This folder cannot be reached, so new clips go to {}. Connect its drive or \
                 choose another folder.",
                fallback.display()
            );
            Some((Field::ClipsFolder, FieldMessage::warning(text)))
        }
        _ => None,
    }
}

/// The field of `game`'s push integration; `None` for a game without one.
pub fn integration_field(game: &GameId) -> Option<Field> {
    let pushes = |game: &&bsp_integration::Game| game.gsi.is_some();
    bsp_games::by_id(game).filter(pushes).map(|game| Field::Integration(game.id))
}

/// What a silent push integration means and how to fix it: the game reads its file only when
/// it starts, so it restarts; with the launch option it needs, if any.
fn silent_words(id: &GameId) -> String {
    let integration = bsp_games::by_id(id);
    let game = integration.map_or(id.as_str(), |game| game.name);
    let option = integration.and_then(|game| game.gsi.as_ref()).and_then(|gsi| gsi.launch_option);
    let launch = option.map_or_else(String::new, |option| {
        format!(
            " It also needs the launch option {option}: set it in Steam under {game}, \
             Properties, General, Launch options."
        )
    });
    format!(
        "{game} sends no game events, so it makes no auto clips. It reads the integration only \
         when it starts: restart {game}.{launch}"
    )
}

fn is_microphone(track: &str) -> bool {
    track.to_ascii_lowercase().contains("mic")
}

/// What the GPU's encoder offers, as far as the app knows it: the chosen GPU's, else that of the
/// GPU the recorder takes when none is chosen or the chosen one is not there
/// (`GpuInfo::is_default`, the high-performance one);
/// `None` when that GPU has no encoder.
pub fn encoder_of(settings: &Settings, gpus: &[GpuInfo]) -> Option<EncodeSupport> {
    gpu_of(settings, gpus).map(|gpu| gpu.encode)
}

/// The GPU [`encoder_of`] speaks of.
pub fn gpu_of<'a>(settings: &Settings, gpus: &'a [GpuInfo]) -> Option<&'a GpuInfo> {
    let has_encoder = |gpu: &&GpuInfo| gpu.encode.offered().next().is_some();
    recording_gpu(settings, gpus).filter(has_encoder)
}

/// The GPU `choice` names, when it is there.
fn chosen_gpu<'a>(choice: &GpuChoice, gpus: &'a [GpuInfo]) -> Option<&'a GpuInfo> {
    gpus.get(choice.position(gpus.iter().map(|gpu| (gpu.luid, gpu.name.as_str())))?)
}

/// The GPU the recorder takes, with or without an encoder: the rule of
/// `bsp_gpu::AdapterChoice::of_setting`.
fn recording_gpu<'a>(settings: &Settings, gpus: &'a [GpuInfo]) -> Option<&'a GpuInfo> {
    let chosen = settings.general.gpu.as_ref().and_then(|choice| chosen_gpu(choice, gpus));
    chosen.or_else(|| gpus.iter().find(|gpu| gpu.is_default))
}

/// What the Graphics card row says: the native SDK that records on the GPU [`gpu_of`] speaks of,
/// else in one line why the GPU records nothing. Without an encoder the row speaks of the chosen
/// GPU, else of the one the recorder takes by default; nothing while the recorder named no GPU.
pub fn backend_words(settings: &Settings, gpus: &[GpuInfo]) -> String {
    // One short line: the row's hint has no second (our own words, sized to the card).
    if let Some(gpu) = gpu_of(settings, gpus) {
        return format!("Records through {}.", gpu.encode.backend.label());
    }
    match recording_gpu(settings, gpus).map(|gpu| gpu.encode.native) {
        Some(NativeRuntime::TooOld) => "No encoder: update the graphics driver.".to_owned(),
        Some(_) => "No hardware encoder on this graphics card.".to_owned(),
        None => String::new(),
    }
}

/// Why the Sharper regions row has no board, if it has none: the encoder of the GPU takes no
/// regions with any codec it offers. While the app does not know the GPU, the board stays, as a
/// codec does ([`codec_choices`]).
pub fn regions_block(encoder: Option<EncodeSupport>) -> Option<String> {
    let encoder = encoder.filter(|encoder| !encoder.regions)?;
    Some(format!("Not with {} on this graphics card.", encoder.backend.label()))
}

/// The 4:4:4 the page offers: per codec, what the GPU that records both encodes and plays back in
/// hardware, going by the player's answers in the settings (`PlaybackSupport::offered`). Nothing
/// while the app does not know the GPU or its decoder: unlike a codec, 4:4:4 is never offered on a
/// guess.
pub fn full_chroma_offer(settings: &Settings, gpus: Option<&[GpuInfo]>) -> FullChroma {
    gpus.and_then(|gpus| gpu_of(settings, gpus)).map_or_else(FullChroma::default, |gpu| {
        PlaybackSupport::offered(&settings.playback, &gpu.name, gpu.driver, gpu.encode)
    })
}

/// Why the 4:4:4 switch is off for a recording in `codec`, if it is: `offer` has 4:4:4, but
/// not for the codec `encoder` records. The words name the codecs that have it.
pub fn full_chroma_block(
    codec: VideoCodec,
    encoder: Option<EncodeSupport>,
    offer: FullChroma,
) -> Option<String> {
    let used = encoder.and_then(|e| e.resolve(codec)).unwrap_or(codec);
    if offer.has(used) {
        return None;
    }
    let with: Vec<&str> = EncodeSupport::PREFERENCE
        .into_iter()
        .filter(|codec| offer.has(*codec))
        .map(VideoCodec::label)
        .collect();
    Some(format!("Only with {} on this graphics card.", with.join(" or ")))
}

/// The codecs the Codec row offers: the ones `encoder` has, and all three while the app does not
/// know the GPU (no recorder answered yet), so a choice is never locked away.
pub fn codec_choices(encoder: Option<EncodeSupport>) -> Vec<VideoCodec> {
    let offered: Vec<VideoCodec> = encoder.map(|e| e.offered().collect()).unwrap_or_default();
    if offered.is_empty() { EncodeSupport::PREFERENCE.to_vec() } else { offered }
}

/// Why the HDR row is off for a recording in `codec`, if it is: HDR needs 10 bits, which H.264
/// never records here (our own rule) and which `encoder` may lack for the codec it records.
pub fn hdr_block(codec: VideoCodec, encoder: Option<EncodeSupport>) -> Option<String> {
    let used = encoder.and_then(|e| e.resolve(codec)).unwrap_or(codec);
    if used == VideoCodec::H264 {
        return Some("H.264 has no HDR here. Choose AV1 or HEVC.".to_owned());
    }
    let lacks = encoder.is_some_and(|e| e.encodes(used) && !e.ten_bit(used));
    lacks.then(|| format!("This GPU records {} in 8 bits only, without HDR.", used.label()))
}

/// The Codec row and the activity log on a codec the GPU lacks.
fn fallback_words(wanted: VideoCodec, used: VideoCodec) -> String {
    format!(
        "This GPU has no {} encoder, so Backspin records {}. Choose a codec from the list.",
        wanted.label(),
        used.label()
    )
}

/// The Sharper regions row and the activity log on an encoder that takes no regions.
fn regions_off_words(codec: VideoCodec) -> String {
    format!(
        "This GPU sharpens no regions in {}, so the picture is recorded evenly. Choose another \
         codec.",
        codec.label()
    )
}

/// The 4:4:4 row and the activity log on a session that records 4:2:0 instead.
fn full_chroma_off_words(why: FullChromaBlock) -> String {
    match why {
        FullChromaBlock::Codec(codec) => format!(
            "{} has no 4:4:4 that this GPU records and plays back, so the picture is recorded \
             in 4:2:0.",
            codec.label()
        ),
        FullChromaBlock::PlaybackUnknown => {
            "Backspin has not checked this GPU's 4:4:4 playback with this driver yet, so the \
             picture is recorded in 4:2:0. The next game start records 4:4:4."
                .to_owned()
        }
        FullChromaBlock::Conversion => {
            "This GPU cannot convert the picture to 4:4:4, so it is recorded in 4:2:0.".to_owned()
        }
    }
}

/// One issue as a sentence for the activity log.
pub fn issue_sentence(issue: &HealthIssue) -> String {
    match issue {
        HealthIssue::StuckCapture { for_span } => {
            format!("No new frame came from the game for {}.", span_words(*for_span))
        }
        HealthIssue::BlackCapture => "The capture shows only black.".to_owned(),
        HealthIssue::GameElevated => {
            "The game runs as administrator, so hotkeys and capture cannot reach it.".to_owned()
        }
        HealthIssue::ExclusiveFullscreen => {
            "The game runs in exclusive fullscreen, which Windows capture cannot see. Switch it \
             to borderless."
                .to_owned()
        }
        HealthIssue::EncoderFailed { detail } => format!("The encoder failed: {detail}"),
        HealthIssue::AudioDeviceLost { track } => format!("The {track} track lost its device."),
        HealthIssue::GameAudioWholeSystem => "This Windows can't record the game on its own, so the Game track has all of your PC's sound.".to_owned(),
        HealthIssue::DiskLow { free } => format!("Only {free} is free on the clips drive."),
        HealthIssue::GsiPortInUse { port } => {
            format!("Another program uses port {port}, which the game integrations report to.")
        }
        HealthIssue::IntegrationSilent { game } => silent_words(game),
        HealthIssue::CodecFallback { wanted, used } => fallback_words(*wanted, *used),
        HealthIssue::SharpRegionsOff { codec } => regions_off_words(*codec),
        HealthIssue::FullChromaOff { why } => full_chroma_off_words(*why),
        HealthIssue::HotkeyTaken { action } => {
            format!("Another program holds the hotkey of {action}.")
        }
        HealthIssue::ClipsFolderUnavailable { folder, fallback } => format!(
            "The clips folder {} cannot be written, so new clips go to {}.",
            folder.display(),
            fallback.display()
        ),
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::Modifiers;
    use bsp_model::units::ByteSize;

    use super::*;

    #[test]
    fn a_taken_gsi_port_offers_the_next_one() {
        let settings = Settings::default();
        let issue = HealthIssue::GsiPortInUse { port: 52_317 };
        let (field, message) = health_message(&issue, &settings).unwrap();
        assert_eq!(field, Field::GsiPort);
        assert!(message.text.contains("port 52317"), "{}", message.text);
        assert_eq!(
            message.remedy,
            Some(Remedy { label: "Use port 52318".to_owned(), fix: Fix::UsePort(52_318) })
        );
    }

    #[test]
    fn a_silent_integration_goes_on_its_game_and_says_to_restart_it() {
        let settings = Settings::default();
        let cs2 = HealthIssue::IntegrationSilent { game: GameId::new("cs2") };
        let (field, message) = health_message(&cs2, &settings).unwrap();
        assert_eq!(field, Field::Integration("cs2"));
        assert_eq!(message.tone, Tone::Warning);
        assert_eq!(message.remedy, None, "only the user can restart the game");
        assert_eq!(
            message.text,
            "Counter-Strike 2 sends no game events, so it makes no auto clips. It reads the \
             integration only when it starts: restart Counter-Strike 2."
        );
        assert_eq!(issue_sentence(&cs2), message.text, "the activity log says the same");
        let dota = issue_sentence(&HealthIssue::IntegrationSilent { game: GameId::new("dota-2") });
        assert!(dota.contains("restart Dota 2. It also needs the launch option"), "{dota}");
        assert!(
            dota.ends_with(
                "-gamestateintegration: set it in Steam under Dota 2, Properties, General, \
                 Launch options."
            ),
            "{dota}"
        );
    }

    #[test]
    fn a_hotkey_another_program_holds_goes_on_its_action() {
        let settings = Settings::default();
        let issue = HealthIssue::HotkeyTaken { action: "save_clip".to_owned() };
        let (field, message) = health_message(&issue, &settings).unwrap();
        assert_eq!(field, Field::Hotkey(HotkeyAction::SaveClip));
        assert!(message.text.contains("F8"), "{}", message.text);
        assert_eq!(message.remedy.unwrap().fix, Fix::ChooseKey(HotkeyAction::SaveClip));
        let unknown = HealthIssue::HotkeyTaken { action: "Push to talk".to_owned() };
        assert!(health_message(&unknown, &settings).is_none());
    }

    #[test]
    fn an_unreachable_clips_folder_warns_on_the_folder_and_names_the_fallback() {
        let fallback = std::path::PathBuf::from(r"C:\Users\Me\AppData\Local\Backspin\fallback");
        let issue = HealthIssue::ClipsFolderUnavailable {
            folder: std::path::PathBuf::from(r"E:\Clips"),
            fallback: fallback.clone(),
        };
        let (field, message) = health_message(&issue, &Settings::default()).unwrap();
        assert_eq!(field, Field::ClipsFolder);
        assert_eq!(message.tone, Tone::Warning);
        assert!(message.text.contains(&fallback.display().to_string()), "{}", message.text);
        assert_eq!(message.remedy, None, "the field's own Change is the way out");
    }

    #[test]
    fn input_wins_over_apply_and_health_and_goes_with_the_next_change() {
        let mut messages = Messages::default();
        let settings = Settings::default();
        let issues = [HealthIssue::GsiPortInUse { port: 52_317 }];
        assert_eq!(messages.set_health(&issues, &settings).len(), 1, "a new issue is logged");
        assert!(messages.set_health(&issues, &settings).is_empty(), "a known one is not");
        messages.apply_failed(Field::GsiPort, "the port is reserved.");
        messages.refuse(Field::GsiPort, FieldMessage::warning("Enter a number."));
        assert_eq!(messages.get(Field::GsiPort).unwrap().text, "Enter a number.");
        messages.refuse(Field::Cooldown, FieldMessage::warning("Too long."));
        messages.changed(Field::Cooldown);
        assert!(
            messages.get(Field::GsiPort).unwrap().text.starts_with("Enter"),
            "other fields stay"
        );
        messages.changed(Field::GsiPort);
        assert!(messages.get(Field::GsiPort).is_none(), "every message of the field goes");
        messages.set_health(&issues, &settings);
        assert!(messages.get(Field::GsiPort).unwrap().text.starts_with("Another program"));
        messages.set_health(&[], &settings);
        assert!(messages.get(Field::GsiPort).is_none());
    }

    #[test]
    fn a_double_binding_and_a_missing_microphone_are_derived() {
        let mut settings = Settings::default();
        settings
            .hotkeys
            .bindings
            .insert(HotkeyAction::Bookmark, Some(Hotkey::key(Modifiers::NONE, 0x77)));
        settings.audio.microphone_device = Some("{gone}".to_owned());
        let mut messages = Messages::default();
        messages.derive(&settings, None, None);
        assert!(messages.get(Field::Hotkey(HotkeyAction::Bookmark)).is_some());
        assert!(messages.get(Field::MicrophoneDevice).is_none(), "no list, no verdict");
        let devices =
            [DeviceInfo { id: "{usb}".to_owned(), name: "USB".to_owned(), is_default: true }];
        messages.derive(&settings, Some(&devices), None);
        assert_eq!(
            messages.get(Field::MicrophoneDevice).unwrap().remedy.as_ref().unwrap().fix,
            Fix::DefaultMicrophone
        );
    }

    #[test]
    fn a_chosen_gpu_without_av1_points_back_to_the_games_gpu() {
        let mut settings = Settings::default();
        settings.general.gpu = Some(7.into());
        let gpus = [GpuInfo {
            luid: 7,
            name: "Old GPU".to_owned(),
            dedicated_memory: ByteSize::from_gib(4),
            driver: 0,
            encode: EncodeSupport::default(),
            is_default: false,
        }];
        let mut messages = Messages::default();
        messages.derive(&settings, None, Some(&gpus));
        let message = messages.get(Field::Gpu).unwrap();
        assert!(message.text.contains("no encoder"));
        assert_eq!(message.remedy.as_ref().unwrap().fix, Fix::DefaultGpu);
        assert_eq!(messages.get(Field::Codec), None, "no codec to fall back to");
    }

    /// Regression: a failed encoder was shown beside the GPU row only when a GPU was chosen, so the
    /// default GPU's failure stayed off the page.
    #[test]
    fn a_failed_encoder_shows_on_the_gpu_row_with_or_without_a_chosen_gpu() {
        let issue = HealthIssue::EncoderFailed { detail: "the AMF runtime refused".to_owned() };
        let (field, message) = health_message(&issue, &Settings::default()).unwrap();
        assert_eq!((field, message.tone), (Field::Gpu, Tone::Error));
        assert_eq!(message.text, "The encoder of this GPU failed: the AMF runtime refused");
        assert_eq!(message.remedy, None, "the default GPU is already in use");
        let mut chosen = Settings::default();
        chosen.general.gpu = Some(7.into());
        let (_, message) = health_message(&issue, &chosen).unwrap();
        assert_eq!(message.remedy.unwrap().fix, Fix::DefaultGpu);
    }

    /// The Codec row's list, its fallback note and the HDR row's reason.
    #[test]
    fn the_codec_list_the_fallback_note_and_the_hdr_reason_follow_the_gpus_encoder() {
        use bsp_model::clip::VideoCodec::{Av1, H264, Hevc};
        use bsp_model::control::CodecSupport::{EightBit, No, TenBit};

        let gpu = |luid, encode| GpuInfo {
            luid,
            name: "GPU".to_owned(),
            dedicated_memory: ByteSize::from_gib(8),
            driver: 0,
            encode,
            is_default: luid == 2,
        };
        let newest =
            EncodeSupport { av1: TenBit, hevc: TenBit, h264: EightBit, ..Default::default() };
        let older = EncodeSupport { av1: No, hevc: EightBit, h264: EightBit, ..Default::default() };
        assert_eq!(codec_choices(None), [Av1, Hevc, H264], "unknown GPU: nothing locked away");
        assert_eq!(codec_choices(Some(EncodeSupport::default())), [Av1, Hevc, H264]);
        assert_eq!(codec_choices(Some(newest)), [Av1, Hevc, H264]);
        assert_eq!(codec_choices(Some(older)), [Hevc, H264]);

        assert_eq!(hdr_block(Av1, None), None);
        assert_eq!(hdr_block(Hevc, Some(newest)), None);
        let h264 = "H.264 has no HDR here. Choose AV1 or HEVC.";
        assert_eq!(hdr_block(H264, None).as_deref(), Some(h264), "our own rule, any GPU");
        assert_eq!(hdr_block(H264, Some(newest)).as_deref(), Some(h264));
        // AV1 falls back to HEVC there, which that GPU records in 8 bits.
        let eight = "This GPU records HEVC in 8 bits only, without HDR.";
        assert_eq!(hdr_block(Av1, Some(older)).as_deref(), Some(eight));

        // The app's answer is the chosen GPU's, else the one the recorder takes by default.
        let mut settings = Settings::default();
        let gpus = [gpu(1, EncodeSupport::default()), gpu(2, older), gpu(3, newest)];
        assert_eq!(encoder_of(&settings, &gpus), Some(older));
        // Regression: a default GPU without an encoder was skipped for the next one with an
        // encoder, which never records.
        let hybrid = [gpu(2, EncodeSupport::default()), gpu(3, newest)];
        assert_eq!(encoder_of(&settings, &hybrid), None, "the default GPU has no encoder");
        settings.general.gpu = Some(9.into());
        assert_eq!(encoder_of(&settings, &gpus), Some(older), "a GPU that is gone");
        settings.general.gpu = Some(3.into());
        assert_eq!(encoder_of(&settings, &gpus), Some(newest));
        let mut messages = Messages::default();
        messages.derive(&settings, None, Some(&gpus));
        assert_eq!(messages.get(Field::Codec), None, "the chosen GPU records AV1");
        settings.general.gpu = Some(2.into());
        messages.derive(&settings, None, Some(&gpus));
        let note = messages.get(Field::Codec).unwrap();
        assert!(note.text.starts_with("This GPU has no AV1 encoder, so Backspin records HEVC."));
        assert!(note.remedy.is_none(), "the list is the way out");
        settings.recording.codec = H264;
        messages.derive(&settings, None, Some(&gpus));
        assert_eq!(messages.get(Field::Codec), None);
    }

    /// A game track that records the whole PC sound says so on the Other apps row, which it stands
    /// in for, and in the activity log in the same words.
    #[test]
    fn the_whole_pc_sound_on_the_game_track_is_a_note_on_the_other_apps_row() {
        let issue = HealthIssue::GameAudioWholeSystem;
        let (field, message) = health_message(&issue, &Settings::default()).unwrap();
        assert_eq!(field, Field::SystemAudio);
        assert_eq!(message.tone, Tone::Warning);
        assert_eq!(message.remedy, None, "no setting brings the game's own sound back");
        assert_eq!(
            message.text,
            "This Windows can't record the game on its own, so the Game track has all of your \
             PC's sound."
        );
        assert_eq!(issue_sentence(&issue), message.text);
    }

    /// An encoder that takes no regions says so on the row that marks them.
    #[test]
    fn regions_the_encoder_cannot_take_are_a_note_on_their_row() {
        let issue = HealthIssue::SharpRegionsOff { codec: VideoCodec::H264 };
        let (field, message) = health_message(&issue, &Settings::default()).unwrap();
        assert_eq!(field, Field::SharpRegions);
        assert_eq!(message.tone, Tone::Warning);
        assert_eq!(
            message.text,
            "This GPU sharpens no regions in H.264, so the picture is recorded evenly. Choose \
             another codec."
        );
        assert_eq!(issue_sentence(&issue), message.text);
    }

    #[test]
    fn a_refused_hotkey_names_its_holder_and_offers_to_move_it() {
        let f9 = Hotkey::key(Modifiers::NONE, 0x78);
        let holder = Refusal::Taken { holder: HotkeyAction::ToggleRecording };
        let message = refusal(f9, holder);
        assert_eq!(message.text, "Start or stop recording already uses F9.");
        assert_eq!(
            message.remedy.unwrap().fix,
            Fix::TakeKey { from: HotkeyAction::ToggleRecording, hotkey: f9 }
        );
    }

    /// The Graphics card row names the native SDK that records, or in one line why none does, and a
    /// GPU without regions has no board.
    #[test]
    fn the_backend_words_and_the_regions_follow_the_gpus_encoder() {
        use bsp_model::control::CodecSupport::EightBit;
        use bsp_model::control::EncoderBackend::{Amf, Nvenc, Vpl};

        let encode = |backend, regions| EncodeSupport {
            h264: EightBit,
            backend,
            regions,
            ..EncodeSupport::default()
        };
        let none = |backend, native| EncodeSupport { backend, native, ..EncodeSupport::default() };
        let on = |luid, encode, is_default| GpuInfo {
            luid,
            name: "GPU".to_owned(),
            dedicated_memory: ByteSize::from_gib(8),
            driver: 0,
            encode,
            is_default,
        };
        let gpu = |luid, encode| on(luid, encode, true);
        let words = |settings: &Settings, gpus: &[GpuInfo]| backend_words(settings, gpus);
        let all = Settings::default();
        let (nvenc, amf, vpl) = (encode(Nvenc, true), encode(Amf, true), encode(Vpl, true));
        assert_eq!(words(&all, &[gpu(1, nvenc)]), "Records through NVENC.");
        assert_eq!(words(&all, &[gpu(1, amf)]), "Records through AMF.");
        assert_eq!(words(&all, &[gpu(1, vpl)]), "Records through oneVPL.");
        let too_old = gpu(2, none(Amf, NativeRuntime::TooOld));
        let missing = gpu(3, none(Vpl, NativeRuntime::Missing));
        let other = gpu(4, EncodeSupport::default());
        let old_words = "No encoder: update the graphics driver.";
        let no_words = "No hardware encoder on this graphics card.";
        assert_eq!(words(&all, std::slice::from_ref(&too_old)), old_words);
        assert_eq!(words(&all, std::slice::from_ref(&missing)), no_words);
        assert_eq!(words(&all, std::slice::from_ref(&other)), no_words, "another vendor");
        // Regression: the row named another GPU's encoder than the one the recorder takes by
        // default.
        let idle = on(1, amf, false);
        assert_eq!(words(&all, &[missing.clone(), idle]), no_words, "the default GPU");
        let default_old = on(2, none(Amf, NativeRuntime::TooOld), true);
        assert_eq!(
            words(&all, &[on(3, none(Vpl, NativeRuntime::Missing), false), default_old]),
            old_words
        );
        let mut chosen = Settings::default();
        chosen.general.gpu = Some(3.into());
        assert_eq!(words(&chosen, &[missing, too_old]), no_words, "the chosen GPU");
        assert_eq!(words(&all, &[]), "", "no GPU named yet");

        assert_eq!(regions_block(None), None, "unknown GPU: the board stays");
        assert_eq!(regions_block(Some(nvenc)), None);
        assert_eq!(
            regions_block(Some(encode(Amf, false))).as_deref(),
            Some("Not with AMF on this graphics card.")
        );
    }
}
