//! The seam between the recorder process and its recording pipeline.
//!
//! `bsp-recorder` (tray, hotkeys, IPC server) drives the pipeline only through the [`Pipeline`]
//! trait, and `bsp-engine` implements it. The trait lives here, in the vocabulary crate, so both
//! sides build and test on their own: the recorder against a fake pipeline, the engine without a
//! tray. The recorder translates [`PipelineEvent`]s and [`PipelineStatus`] into `bsp-ipc` notices;
//! the engine never links `bsp-ipc` (rule `rust`, Workspace). The status is the state of the game
//! that holds the capture, with the list of every running game beside it
//! ([`PipelineStatus::running`]).
//!
//! Calls on the trait come from the recorder's control thread and must return quickly: the
//! pipeline queues the work on its own threads and reports the result as an event through the
//! [`PipelineSink`] it got at start. A command never blocks on a disk write or a GPU wait.

pub mod codec_test;

use std::path::PathBuf;

use bsp_i18n::{Text, t, text};
use serde::{Deserialize, Serialize};

use self::codec_test::{CodecTests, TestedGpu};
use crate::clip::{ClipKind, VideoCodec};
use crate::game::{DetectedGame, GameId, GameIntegration};
use crate::ids::{ClipId, RecordingId};
use crate::settings::{HotkeyAction, Settings};
use crate::stats::{HealthIssue, PipelineStats, RecorderState};
use crate::time::{TimeSpan, Timestamp};
use crate::units::ByteSize;

/// What the user asked for, by hotkey, tray menu or the app. `at` is the moment of the request
/// on the QPC timeline (the hotkey press, not the time the command reached the pipeline), so a
/// clip ends where the user pressed (rule `testing`, `clip_window_uses_event_time_not_save_time`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PipelineCommand {
    /// Save the last `length` of the replay buffer up to `at`; `None` is the clip length of the
    /// settings.
    SaveClip {
        length: Option<TimeSpan>,
        at: Timestamp,
    },
    ToggleReplayBuffer,
    /// Starts a recording; nothing while one runs.
    StartRecording {
        at: Timestamp,
    },
    /// Ends this recording; nothing when it is over already. The app's switch and the tray's entry
    /// name the one they showed, whoever started it.
    StopRecording {
        id: RecordingId,
        at: Timestamp,
    },
    /// The key, which is pressed without looking: starts a recording, ends the user's own, and
    /// makes one an add-on started the user's.
    ToggleRecording {
        at: Timestamp,
    },
    /// A marker without a clip; it lands in the sidecar of the clip or recording that holds it.
    Bookmark {
        at: Timestamp,
    },
    /// The detected games the recorder remembers (`games.json`) with the user's Record
    /// switches: once before the first settings, and again after each switch. A game whose
    /// switch went off stops its session at once (`crate::game` module `detected`).
    RememberedGames(Vec<DetectedGame>),
    /// Measure the microphone `device` (`None`: the default one, as `AudioSettings`) for
    /// [`MIC_METER_LEASE`] from now: the Audio page's "Test your microphone" bar. The app repeats
    /// it while the page is open; the meter stops once the lease ran out, so a closed or crashed
    /// app leaves no open microphone behind. Levels arrive as [`PipelineEvent::MicLevel`].
    MeterMicrophone {
        device: Option<String>,
    },
}

/// How long one [`PipelineCommand::MeterMicrophone`] keeps the meter running (our own: the app
/// repeats it every second, so one lost repeat does not stop the bar).
pub const MIC_METER_LEASE: TimeSpan = TimeSpan::from_secs(3);
/// The most microphone levels per second (our own bound: at most 20 Hz).
pub const MIC_LEVELS_PER_SEC: u32 = 20;

impl PipelineCommand {
    /// The name of the switch of a detected game, which the tray flips too.
    pub const RECORD_DETECTED: Text = text!("command.detected_game");
    pub const TEST_MICROPHONE: Text = text!("command.microphone");

    /// The name of the command for a failure message ("Save clip failed: ...").
    pub const fn text(&self) -> Text {
        match self {
            Self::SaveClip { .. } => HotkeyAction::SaveClip.text(),
            Self::ToggleReplayBuffer => HotkeyAction::ToggleReplayBuffer.text(),
            Self::StartRecording { .. }
            | Self::StopRecording { .. }
            | Self::ToggleRecording { .. } => HotkeyAction::ToggleRecording.text(),
            Self::Bookmark { .. } => HotkeyAction::Bookmark.text(),
            Self::RememberedGames(_) => Self::RECORD_DETECTED,
            Self::MeterMicrophone { .. } => Self::TEST_MICROPHONE,
        }
    }

    /// [`Self::text`] in the language in use.
    pub fn label(&self) -> &'static str {
        self.text().get()
    }
}

/// What the pipeline reports back on its own, through the [`PipelineSink`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PipelineEvent {
    /// A clip, recording or export was written; its sidecar sits next to `video_path`.
    ClipSaved { id: ClipId, video_path: PathBuf, kind: ClipKind },
    /// [`Pipeline::status`] changed (state or health); the recorder sends a status notice and
    /// updates the tray icon.
    StatusChanged,
    /// A command could not be carried out; `what` is [`PipelineCommand::text`] or the label of
    /// what failed on its own ("Counter-Strike 2 integration").
    CommandFailed { what: String, reason: String },
    /// A detected game was added or changed (a new game, a new executable, a new session); the
    /// recorder takes it into `games.json` with its own Record switch kept.
    GameRemembered(DetectedGame),
    /// What the game integrations do now changed (`crate::game` module `integration`): the whole
    /// list, sent on a change only and at most once a second.
    IntegrationsChanged(Vec<GameIntegration>),
    /// The microphone's level while [`PipelineCommand::MeterMicrophone`] holds the meter, at
    /// most [`MIC_LEVELS_PER_SEC`] a second.
    MicLevel(MicLevel),
}

/// A keyboard with analog keys the recorder found, for the line under "Record press depth". The
/// recorder answers `bsp_ipc::Command::ListAnalogKeyboards` with the list and tells every app when
/// it changes; an empty list is "No keyboard with analog keys found".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalogKeyboard {
    /// The device's own product string.
    pub name: String,
    pub state: AnalogState,
}

/// What the recorder does with an [`AnalogKeyboard`]. Each is a state, not an error: the page
/// shows its line in secondary text, without a warning sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalogState {
    /// Found; it is read from the next session with press depth on.
    Ready,
    /// A game runs and its depth is recorded.
    Live,
    /// A Razer board that sent no depth: it sends it only while Razer Synapse runs.
    SilentWithoutSynapse,
    /// Found, but it sent no depth in the last session.
    Silent,
    /// Another program holds its collection without sharing it.
    Held,
    /// It reports depth only when a program keeps asking it, and the recorder never sends
    /// anything to a keyboard (rule `anticheat`, AC-03).
    AskedOnly,
    /// A second keyboard with analog keys; the recorder reads one.
    NotRead,
}

impl AnalogKeyboard {
    /// The line while the recorder found none.
    pub const NONE_FOUND: Text = text!("keyboard.none");

    /// The line under "Record press depth" for this keyboard.
    pub fn line(&self) -> String {
        let name = &self.name;
        match self.state {
            AnalogState::Ready => t!("keyboard.ready", name),
            AnalogState::Live => t!("keyboard.live", name),
            AnalogState::SilentWithoutSynapse => t!("keyboard.silent_without_synapse", name),
            AnalogState::Silent => t!("keyboard.silent", name),
            AnalogState::Held => t!("keyboard.held", name),
            AnalogState::AskedOnly => t!("keyboard.asked_only", name),
            AnalogState::NotRead => t!("keyboard.not_read", name),
        }
    }
}

/// The microphone's loudness as the fill of the "Test your microphone" bar: the peak of the last
/// twentieth of a second on a decibel scale, [`MicLevel::FLOOR_DB`] and below empty, full scale
/// (0 dBFS) full.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MicLevel(u8);

/// What the bar says under it (our own bounds: the level of speech on a headset microphone sits
/// in the middle of the scale; near full scale it clips).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelVerdict {
    /// Below 5 %: nothing to hear.
    Silent,
    /// Below 30 %.
    TooQuiet,
    /// 30 to 90 %.
    Good,
    /// Above 90 %.
    TooLoud,
}

impl LevelVerdict {
    pub fn label(self) -> &'static str {
        match self {
            Self::Silent => t!("level.silent"),
            Self::TooQuiet => t!("level.quiet"),
            Self::Good => t!("level.good"),
            Self::TooLoud => t!("level.loud"),
        }
    }
}

impl MicLevel {
    /// The level of an empty bar.
    pub const FLOOR_DB: f32 = -60.0;

    /// The level of a peak sample magnitude (1.0 is full scale).
    pub fn from_peak(peak: f32) -> Self {
        if peak.is_nan() || peak <= 0.0 {
            return Self(0);
        }
        let db = 20.0 * peak.min(1.0).log10();
        let percent = ((db - Self::FLOOR_DB) / -Self::FLOOR_DB * 100.0).clamp(0.0, 100.0);
        // In 0 to 100 after the clamp, so the cast keeps the value.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=100"
        )]
        let percent = percent.round() as u8;
        Self(percent)
    }

    /// The bar's fill, 0 to 100.
    pub const fn percent(self) -> u8 {
        self.0
    }

    pub const fn verdict(self) -> LevelVerdict {
        match self.0 {
            0..5 => LevelVerdict::Silent,
            5..30 => LevelVerdict::TooQuiet,
            30..=90 => LevelVerdict::Good,
            _ => LevelVerdict::TooLoud,
        }
    }
}

/// The pipeline's state, counters and open health issues at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PipelineStatus {
    pub state: RecorderState,
    pub stats: PipelineStats,
    pub health: Vec<HealthIssue>,
    /// A remembered game the user switched off whose window the watcher sees: it has no
    /// session, and the tray offers "Record `<name>`" for it (`crate::game` module `detected`).
    pub switched_off: Option<GameId>,
    /// The process id of the window the session captures, while a game runs. The recorder's game
    /// hotkeys act only while a window of this process is in the foreground.
    pub game_pid: Option<u32>,
    /// Every running game, one run each, the one that holds the capture first. `state`,
    /// `game_pid` and `stats` stay the holder's alone, so the tray icon, the game hotkeys and the
    /// input capture follow the holder; the tray's tooltip names the others. Empty while no game
    /// runs.
    pub running: Vec<RunningGame>,
    /// The recording that runs was started by an add-on and is not the user's.
    pub is_recording_lent: bool,
}

/// One running game in [`PipelineStatus::running`] and in the recorder's status notice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningGame {
    /// The game of the run (catalog, added, store or detected id).
    pub game: GameId,
    /// The process of the window the watcher sees.
    pub pid: u32,
    /// Its session buffers and its replay buffer is held, so clips can be cut from it: false
    /// while its game's replay buffer is off, and for a parked run whose buffer was released after
    /// its buffer length.
    pub buffering: bool,
    /// It does not hold the capture: its buffer is kept, unwritten, until the game is in front
    /// again or has been out of front for the buffer's length.
    pub parked: bool,
}

/// Where the pipeline sends its events. It is called from pipeline threads, so it must not block:
/// the recorder's sink only puts the event on its control queue.
pub type PipelineSink = Box<dyn Fn(PipelineEvent) + Send + Sync>;

/// A microphone the settings can choose (`AudioSettings::microphone_device`); game and system
/// audio come from process loopback and need no device choice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// The WASAPI endpoint id.
    pub id: String,
    /// The name Windows shows ("Microphone (USB Audio)").
    pub name: String,
    /// The default capture device of the communications role.
    pub is_default: bool,
}

/// A GPU the settings can choose (`GeneralSettings::gpu`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuInfo {
    /// The adapter LUID as one number (high part shifted left by 32).
    pub luid: u64,
    pub name: String,
    pub dedicated_memory: ByteSize,
    /// What the hardware encoder on this adapter encodes.
    pub encode: EncodeSupport,
    /// The version of the adapter's driver as DXGI names it (four 16-bit parts in one number),
    /// 0 when it is unknown. With the name it says which GPU a [`PlaybackSupport`] is about.
    #[serde(default)]
    pub driver: u64,
    /// The recorder records on this GPU when the settings name none: the high-performance adapter
    /// (`bsp_gpu::AdapterChoice::of_setting`), so the settings' rows describe the GPU
    /// that records. An answer from before it names none.
    #[serde(default)]
    pub is_default: bool,
}

/// What a hardware encoder does with one codec.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodecSupport {
    /// The encoder does not offer the codec.
    #[default]
    No,
    /// 8-bit only.
    EightBit,
    /// 8-bit and 10-bit.
    TenBit,
}

/// The GPU vendor's native encoder SDK a GPU records through: NVIDIA's NVENC, AMD's AMF, Intel's
/// oneVPL, and nothing else. The recorder picks it by the adapter's vendor alone
/// (`bsp_encode::encode_support`); there is no choice and no fallback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncoderBackend {
    /// The default: what every recorder used before the encoder was picked by the GPU's vendor.
    #[default]
    Nvenc,
    Amf,
    Vpl,
}

impl EncoderBackend {
    /// The name log lines, health texts and the settings show.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Nvenc => "NVENC",
            Self::Amf => "AMF",
            Self::Vpl => "oneVPL",
        }
    }
}

/// Whether the GPU vendor's own encoder runtime records: it does, or it is missing or
/// too old, and the GPU then records nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeRuntime {
    #[default]
    Used,
    Missing,
    TooOld,
}

/// The codecs a GPU's hardware encoder offers, as the encoder itself reports them: the
/// settings offer only these, and a stored codec the GPU lacks falls back by
/// [`EncodeSupport::resolve`]. The default is "nothing", the answer of a GPU without an encoder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncodeSupport {
    pub av1: CodecSupport,
    pub hevc: CodecSupport,
    pub h264: CodecSupport,
    /// What the encoder encodes in 4:4:4. Not yet what the settings offer: that also
    /// needs the hardware decoder ([`PlaybackSupport`], [`FullChroma::both`]).
    #[serde(default)]
    pub full_chroma: FullChroma,
    /// The backend that answered and records on this GPU. An answer from before the
    /// backends existed is NVENC's.
    #[serde(default)]
    pub backend: EncoderBackend,
    /// Whether the vendor's own runtime records, or why it cannot: the GPU row says so.
    #[serde(default)]
    pub native: NativeRuntime,
    /// Whether at least one offered codec takes sharper regions. An answer
    /// from before the backends existed is NVENC's, which takes them.
    #[serde(default = "regions_by_default")]
    pub regions: bool,
    /// What the recorder's codec test found on this GPU with this driver; the encoder itself
    /// answers without one, and so does an older recorder.
    #[serde(default)]
    pub tests: CodecTests,
}

/// The `regions` of an answer that does not name them: an older recorder's, which is NVENC.
const fn regions_by_default() -> bool {
    true
}

/// What a hardware encoder or a hardware decoder does with 4:4:4 video, per codec and up to
/// which bit depth. The default is "nothing", which is also the answer of a GPU nobody
/// asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FullChroma {
    pub av1: CodecSupport,
    pub hevc: CodecSupport,
    pub h264: CodecSupport,
}

impl FullChroma {
    pub const fn of(self, codec: VideoCodec) -> CodecSupport {
        match codec {
            VideoCodec::Av1 => self.av1,
            VideoCodec::Hevc => self.hevc,
            VideoCodec::H264 => self.h264,
        }
    }

    /// Whether `codec` works in 4:4:4 at 8 bits, the depth of an SDR recording.
    pub fn has(self, codec: VideoCodec) -> bool {
        self.of(codec) != CodecSupport::No
    }

    /// Whether any codec works in 4:4:4.
    pub fn any(self) -> bool {
        EncodeSupport::PREFERENCE.into_iter().any(|codec| self.has(codec))
    }

    /// What both `self` and `other` do: per codec the lesser of the two. The encoder's answer
    /// and the decoder's give what a GPU records and plays back in hardware.
    #[must_use]
    pub fn both(self, other: Self) -> Self {
        Self {
            av1: self.av1.min(other.av1),
            hevc: self.hevc.min(other.hevc),
            h264: self.h264.min(other.h264),
        }
    }
}

/// Which decoder said what it plays ([`PlaybackSupport`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskedDecoder {
    /// The GPU vendor's own, which the app played with up to version 0.7: what it takes says nothing
    /// about the one there is now.
    #[default]
    Vendor,
    /// Windows' decoder interface.
    Windows,
}

/// What the app's player decodes in hardware on one GPU, as its decoder answered. The app asks and
/// keeps the answer (`Settings::playback`); the recorder records 4:4:4 only where an answer for its GPU
/// and that GPU's driver says the clip will play. An answer for another GPU or another driver version
/// counts as no answer, and so does one of another decoder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybackSupport {
    /// The adapter's name, as [`GpuInfo::name`].
    pub gpu: String,
    /// The driver version the answer was given by, as [`GpuInfo::driver`].
    pub driver: u64,
    #[serde(default)]
    pub asked: AskedDecoder,
    /// What the hardware decoder plays in 4:4:4.
    pub full_chroma: FullChroma,
}

impl PlaybackSupport {
    /// Whether the answer is about the GPU `name` with the driver `driver`; an unknown driver
    /// version (0) matches nothing.
    pub fn is_about(&self, name: &str, driver: u64) -> bool {
        let is_current = self.asked == AskedDecoder::Windows;
        is_current && driver != 0 && self.driver == driver && self.gpu == name
    }

    /// What the GPU `name` with `driver` and the encoder's answer `encode` records in 4:4:4
    /// and plays back in hardware, going by the answers in `known`: nothing without an answer
    /// about exactly that GPU and driver.
    pub fn offered(known: &[Self], name: &str, driver: u64, encode: EncodeSupport) -> FullChroma {
        known
            .iter()
            .find(|answer| answer.is_about(name, driver))
            .map_or_else(FullChroma::default, |answer| encode.full_chroma.both(answer.full_chroma))
    }
}

impl EncodeSupport {
    /// The order a missing codec falls back in: the best compression first.
    pub const PREFERENCE: [VideoCodec; 3] = [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264];

    pub const fn of(self, codec: VideoCodec) -> CodecSupport {
        match codec {
            VideoCodec::Av1 => self.av1,
            VideoCodec::Hevc => self.hevc,
            VideoCodec::H264 => self.h264,
        }
    }

    pub fn encodes(self, codec: VideoCodec) -> bool {
        self.of(codec) != CodecSupport::No
    }

    /// Whether the encoder takes 10-bit input for `codec`.
    pub fn ten_bit(self, codec: VideoCodec) -> bool {
        self.of(codec) == CodecSupport::TenBit
    }

    /// The codecs the encoder offers, in the order of [`EncodeSupport::PREFERENCE`].
    pub fn offered(self) -> impl Iterator<Item = VideoCodec> {
        Self::PREFERENCE.into_iter().filter(move |codec| self.encodes(*codec))
    }

    /// The codec a session records when the settings ask for `wanted`: `wanted` where the
    /// encoder offers it and the codec test did not find it broken, else the first such one.
    /// Where every offered codec is broken nothing is better than the setting: `wanted` where it
    /// is offered, else the first offered; `None` when none is.
    pub fn resolve(self, wanted: VideoCodec) -> Option<VideoCodec> {
        let first = |is_wanted: &dyn Fn(VideoCodec) -> bool| {
            let codecs = [wanted].into_iter().chain(Self::PREFERENCE);
            codecs.into_iter().find(|codec| self.encodes(*codec) && is_wanted(*codec))
        };
        first(&|codec| !self.tests.is_broken(codec)).or_else(|| first(&|_| true))
    }

    /// Whether the codec test found every codec the encoder offers broken.
    pub fn is_all_broken(self) -> bool {
        self.offered().next().is_some() && self.offered().all(|codec| self.tests.is_broken(codec))
    }
}

/// Lists the GPUs ([`Pipeline::gpus`]).
pub type ListGpus = Box<dyn FnOnce() -> Vec<GpuInfo> + Send>;

/// The recording pipeline as the recorder process sees it. `bsp-engine` implements it; tests of
/// the recorder use a fake.
pub trait Pipeline: Send {
    /// Applies changed settings: capture rate and size, encoder, audio tracks, auto-clip rules,
    /// the game integrations (install or remove each push integration's config file, start or
    /// stop their listener, start or stop the poll threads of the running games), storage
    /// budgets. Called once at start and after every `ReloadSettings`.
    fn apply_settings(&mut self, settings: &Settings);

    /// Starts the command; its result arrives as a [`PipelineEvent`].
    fn command(&mut self, command: PipelineCommand);

    /// The current state, counters and health; cheap, the recorder calls it about once a second
    /// while a game runs.
    fn status(&self) -> PipelineStatus;

    /// The microphones the settings can offer.
    fn audio_devices(&self) -> Vec<DeviceInfo>;

    /// The GPUs the settings can offer. A card nobody asked before is asked in the call of
    /// [`ListGpus`], which loads its driver: up to half a second, for a thread that may wait.
    fn gpus(&self) -> ListGpus;

    /// What the codec test found so far, on every GPU it ran on: [`Self::gpus`] names it from now
    /// on, and the next session records no codec that is broken there.
    fn set_tested_gpus(&mut self, tested: &[TestedGpu]);

    /// Stops capture, finishes a running recording and the clip writes in flight, and joins the
    /// pipeline's threads.
    fn shutdown(self: Box<Self>);
}

#[cfg(test)]
mod tests {
    use super::codec_test::CodecVerdict;
    use super::*;

    #[test]
    fn the_mic_level_is_a_decibel_bar_and_names_its_verdict() {
        let level = |peak: f32| MicLevel::from_peak(peak).percent();
        assert_eq!(
            (level(1.0), level(2.0), level(0.0), level(-1.0), level(f32::NAN)),
            (100, 100, 0, 0, 0)
        );
        assert_eq!(level(0.1), 67, "-20 dBFS");
        assert_eq!(level(0.001), 0, "-60 dBFS and below are empty");
        assert_eq!(level(0.01), 33, "-40 dBFS");
        let verdict = |peak: f32| MicLevel::from_peak(peak).verdict();
        assert_eq!(verdict(0.0), LevelVerdict::Silent);
        assert_eq!(verdict(0.005), LevelVerdict::TooQuiet);
        assert_eq!(verdict(0.1), LevelVerdict::Good);
        assert_eq!(verdict(0.95), LevelVerdict::TooLoud);
    }

    #[test]
    fn a_codec_the_encoder_lacks_falls_back_in_the_order_av1_hevc_h264() {
        use CodecSupport::{EightBit, No, TenBit};
        use VideoCodec::{Av1, H264, Hevc};
        let all = EncodeSupport { av1: TenBit, hevc: TenBit, h264: EightBit, ..Default::default() };
        assert_eq!(all.offered().collect::<Vec<_>>(), [Av1, Hevc, H264]);
        assert_eq!([Av1, Hevc, H264].map(|c| all.resolve(c)), [Some(Av1), Some(Hevc), Some(H264)]);
        assert_eq!([Av1, Hevc, H264].map(|c| all.ten_bit(c)), [true, true, false]);
        // No AV1 encoder: a stored AV1 becomes HEVC, the other two stay.
        let older = EncodeSupport { av1: No, ..all };
        assert_eq!(older.offered().collect::<Vec<_>>(), [Hevc, H264]);
        assert_eq!(
            [Av1, Hevc, H264].map(|c| older.resolve(c)),
            [Some(Hevc), Some(Hevc), Some(H264)]
        );
        // H.264 only: everything becomes H.264; a stored HEVC never climbs to a codec not asked.
        let oldest = EncodeSupport { av1: No, hevc: No, h264: EightBit, ..Default::default() };
        assert_eq!([Av1, Hevc, H264].map(|c| oldest.resolve(c)), [Some(H264); 3]);
        // AV1 and H.264 without HEVC: a stored HEVC takes the best one there is.
        let odd = EncodeSupport { hevc: No, ..all };
        assert_eq!(odd.resolve(Hevc), Some(Av1));
        assert_eq!(EncodeSupport::default().resolve(Av1), None);
        assert_eq!(EncodeSupport::default().offered().count(), 0);
    }

    #[test]
    fn a_broken_codec_falls_back_as_a_missing_one_until_nothing_works() {
        use CodecSupport::{EightBit, TenBit};
        use CodecVerdict::{PlaybackFailed, RecordingFailed, Works};
        use VideoCodec::{Av1, H264, Hevc};
        let mut card =
            EncodeSupport { av1: TenBit, hevc: TenBit, h264: EightBit, ..Default::default() };
        let picks = |card: EncodeSupport| [Av1, Hevc, H264].map(|c| card.resolve(c).unwrap());
        card.tests.set(Av1, RecordingFailed);
        assert_eq!(picks(card), [Hevc, Hevc, H264], "HEVC was not tried, which blames nothing");
        card.tests.set(Hevc, PlaybackFailed);
        assert_eq!(picks(card), [H264; 3]);
        assert_eq!(card.offered().count(), 3, "the list still names them");
        card.tests.set(H264, RecordingFailed);
        assert_eq!(picks(card), [Av1, Hevc, H264], "nothing works: the setting stays");
        assert!(card.is_all_broken());
        card.tests.set(Av1, Works);
        assert_eq!(picks(card), [Av1; 3], "a later test brings it back");
        assert!(!card.is_all_broken() && !EncodeSupport::default().is_all_broken());
    }

    #[test]
    fn encode_support_keeps_its_wire_names() {
        let support = EncodeSupport {
            av1: CodecSupport::TenBit,
            hevc: CodecSupport::EightBit,
            h264: CodecSupport::No,
            full_chroma: FullChroma { hevc: CodecSupport::EightBit, ..FullChroma::default() },
            backend: EncoderBackend::Vpl,
            native: NativeRuntime::Missing,
            regions: false,
            tests: CodecTests::default(),
        };
        let json = serde_json::to_string(&support).unwrap();
        let old = r#"{"av1":"ten_bit","hevc":"eight_bit","h264":"no""#;
        let chroma = r#""full_chroma":{"av1":"no","hevc":"eight_bit","h264":"no"}"#;
        let backend = r#""backend":"vpl","native":"missing","regions":false"#;
        let tests = r#""tests":{"av1":null,"hevc":null,"h264":null}"#;
        assert_eq!(json, format!("{old},{chroma},{backend},{tests}}}"));
        assert_eq!(serde_json::from_str::<EncodeSupport>(&json).unwrap(), support);
        // An answer from before the backends is NVENC's, with regions.
        let nvenc: EncodeSupport = serde_json::from_str(&format!("{old},{chroma}}}")).unwrap();
        let older = EncodeSupport {
            backend: EncoderBackend::Nvenc,
            native: NativeRuntime::Used,
            regions: true,
            ..support
        };
        assert_eq!(nvenc, older);
        // An answer from before 4:4:4 names none.
        let before: EncodeSupport = serde_json::from_str(&format!("{old}}}")).unwrap();
        assert_eq!(before, EncodeSupport { full_chroma: FullChroma::default(), ..older });
        let names = [EncoderBackend::Nvenc, EncoderBackend::Amf, EncoderBackend::Vpl]
            .map(|backend| serde_json::to_string(&backend).unwrap());
        assert_eq!(names, [r#""nvenc""#, r#""amf""#, r#""vpl""#]);
    }

    #[test]
    fn full_chroma_is_offered_only_where_encoder_and_decoder_of_that_gpu_and_driver_agree() {
        use CodecSupport::{EightBit, No, TenBit};
        use VideoCodec::{Av1, H264, Hevc};
        // The encoder does HEVC and H.264 in 4:4:4, the decoder only HEVC.
        let encode = EncodeSupport {
            av1: TenBit,
            hevc: TenBit,
            h264: EightBit,
            full_chroma: FullChroma { av1: No, hevc: TenBit, h264: EightBit },
            ..EncodeSupport::default()
        };
        let decode = FullChroma { av1: No, hevc: EightBit, h264: No };
        let asked = AskedDecoder::Windows;
        let gpu = "GPU A".to_owned();
        let known = [PlaybackSupport { gpu, driver: 7, asked, full_chroma: decode }];
        let offered = PlaybackSupport::offered(&known, "GPU A", 7, encode);
        assert_eq!([Av1, Hevc, H264].map(|c| offered.has(c)), [false, true, false]);
        assert_eq!(offered.hevc, EightBit, "the lesser of the two depths");
        assert!(offered.any());
        // Another driver, another GPU and an unknown driver offer nothing; nor does no answer.
        for (name, driver) in [("GPU A", 8), ("GPU B", 7), ("GPU A", 0)] {
            let offered = PlaybackSupport::offered(&known, name, driver, encode);
            assert!(!offered.any(), "{name} {driver}");
        }
        let unknown = [PlaybackSupport { driver: 0, ..known[0].clone() }];
        assert!(!PlaybackSupport::offered(&unknown, "GPU A", 0, encode).any());
        assert!(!PlaybackSupport::offered(&[], "GPU A", 7, encode).any());
        // An answer that names no decoder came from the vendor's own, before Windows' interface.
        let chroma = r#"{"av1":"no","hevc":"ten_bit","h264":"no"}"#;
        let kept = format!(r#"[{{"gpu":"GPU A","driver":7,"full_chroma":{chroma}}}]"#);
        let kept: Vec<PlaybackSupport> = serde_json::from_str(&kept).unwrap();
        assert!(!PlaybackSupport::offered(&kept, "GPU A", 7, encode).any());
        // A decoder that could, behind an encoder that cannot, offers nothing either.
        let plain = EncodeSupport { full_chroma: FullChroma::default(), ..encode };
        assert!(!PlaybackSupport::offered(&known, "GPU A", 7, plain).any());
    }
}
