//! The messages of the recorder's pipe: [`Command`] from the app (and the add-ons, which only
//! ask for the status), [`Notice`] from the recorder, as serde JSON inside the frames of
//! [`crate::frame`]. [`Protocol`] ties a pipe's two message types together, so the server and the
//! client serve this pipe ([`RecorderPipe`]) and an add-on's ([`crate::AddonPipe`]) alike.
//!
//! Both enums are adjacently tagged (`{"type": "save_clip", "body": {...}}`), so a variant can
//! carry a plain value (`AudioDevices([...])`), which internal tagging
//! refuses. A peer that receives a variant it does not know gets a decode error for that one
//! message and keeps the connection: the server answers it with [`Notice::CommandFailed`], the
//! client skips it. The app and the recorder ship together, so a mismatch only happens while an
//! old recorder still runs after an update; [`Notice::Status`] carries the recorder's version so
//! the app can see that and restart it. An old recorder answers [`Command::MeterMicrophone`] with
//! a failure and sends no level, so the Audio page's bar stays empty until it restarts; it
//! answers [`Command::AddGame`], [`Command::ListAnalogKeyboards`],
//! [`Command::ListRunningPrograms`] and [`Command::SetGameRecording`] with a failure as well. Its
//! [`Notice::Integrations`] still lists event kinds per source, which the app reads over: a
//! game's kinds are its declarations (`bsp-games`), not part of the status. Its
//! [`Notice::Status`] lists no running games and names no switched-off game; the fields read as
//! empty.
//!
//! - [`export`]: what the app and an export worker tell each other, over the worker's standard
//!   streams, not this pipe.

pub mod export;

use std::fmt;
use std::path::PathBuf;

use bsp_model::control::{AnalogKeyboard, DeviceInfo, GpuInfo, MicLevel, RunningGame};
use bsp_model::game::{DetectedGame, GameId, GameIntegration};
use bsp_model::ids::ClipId;
use bsp_model::stats::{HealthIssue, PipelineStats, RecorderState};
use bsp_model::time::TimeSpan;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The messages of one pipe: what its clients send, what its server sends, and the server's
/// answer to a message it cannot decode.
pub trait Protocol: 'static {
    type Command: Serialize + DeserializeOwned + Send + 'static;
    type Notice: Serialize + DeserializeOwned + Send + fmt::Debug + 'static;

    /// The answer to a command that does not decode (another version's, or garbage); the
    /// connection stays.
    fn undecodable(reason: String) -> Self::Notice;
}

/// The recorder's pipe: [`Command`] in, [`Notice`] out.
#[derive(Clone, Copy, Debug)]
pub enum RecorderPipe {}

impl Protocol for RecorderPipe {
    type Command = Command;
    type Notice = Notice;

    fn undecodable(reason: String) -> Notice {
        Notice::CommandFailed { what: "Unknown command".to_owned(), reason }
    }
}

/// What the app asks the recorder to do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "body")]
pub enum Command {
    /// Save the last `length` of the replay buffer; `None` is the clip length of the settings.
    SaveClip {
        length: Option<TimeSpan>,
    },
    ToggleReplayBuffer,
    ToggleRecording,
    Bookmark,
    /// `settings.json` changed; read it again and apply it.
    ReloadSettings,
    /// Answer with one [`Notice::Status`] to this client (also the readiness probe, rule
    /// `execution`).
    QueryStatus,
    /// Answer with [`Notice::AudioDevices`].
    ListAudioDevices,
    /// Answer with [`Notice::Gpus`].
    ListGpus,
    /// Stop the recorder process (after an update, or from the app's tray menu).
    Shutdown,
    /// Answer with [`Notice::DetectedGames`].
    ListDetectedGames,
    /// Answer with [`Notice::Integrations`], or [`Notice::CommandFailed`] while the pipeline does
    /// not run.
    ListIntegrations,
    /// Measure the microphone `device` (`None`: the default one) for the next 3 s
    /// (`bsp_model::control::MIC_METER_LEASE`); the Audio page repeats it every second while it is
    /// open. Levels arrive as [`Notice::MicLevel`].
    MeterMicrophone {
        device: Option<String>,
    },
    /// Add the game whose program file is at `path`, a full path to an `.exe`, so it records
    /// wherever it runs, windowed or in full screen, and can have settings of its own
    /// (`bsp_model::game` module `detected`, `Discovery::Added`). The asking app gets
    /// [`Notice::GameAdded`]; when the list changed, every app gets [`Notice::DetectedGames`]
    /// first. A catalog game's program answers with its id and changes nothing; a remembered
    /// game's program answers with its id and records it again when the user had switched it
    /// off. A path that is no existing `.exe` and Backspin's own programs answer
    /// [`Notice::CommandFailed`] with a reason that names the fix.
    AddGame {
        path: PathBuf,
    },
    /// Answer with [`Notice::AnalogKeyboards`]: the Recording page asks when it opens, for the
    /// line under "Record press depth".
    ListAnalogKeyboards,
    /// Answer with [`Notice::RunningPrograms`]: the programs that draw with the GPU right now,
    /// for the "Running now" list of Add a game, which asks when it opens and on Refresh. The
    /// recorder measures for about a second on a worker of its own; a second ask meanwhile gets
    /// the same answer.
    ListRunningPrograms,
    /// Switch the recording of the remembered game `game` on or off, as the recorder's tray does
    /// ("Record `<name>`", "Don't record `<name>`"); the quick settings switch a game the user
    /// switched off back on with it. Every app gets [`Notice::DetectedGames`] and a
    /// [`Notice::Status`] after the change; a game the recorder does not remember answers
    /// [`Notice::CommandFailed`] to the asking app.
    SetGameRecording {
        game: GameId,
        record: bool,
    },
}

impl Command {
    /// The English name of the command for a failure message ("Save clip failed: ...").
    pub const fn label(&self) -> &'static str {
        match self {
            Self::SaveClip { .. } => "Save clip",
            Self::ToggleReplayBuffer => "Replay buffer on/off",
            Self::ToggleRecording => "Start/stop recording",
            Self::Bookmark => "Bookmark",
            Self::ReloadSettings => "Apply settings",
            Self::QueryStatus => "Status",
            Self::ListAudioDevices => "List audio devices",
            Self::ListGpus => "List GPUs",
            Self::Shutdown => "Stop recorder",
            Self::ListDetectedGames => "List detected games",
            Self::ListIntegrations => "List game integrations",
            Self::MeterMicrophone { .. } => "Test your microphone",
            Self::AddGame { .. } => "Add a game",
            Self::ListAnalogKeyboards => "List keyboards with analog keys",
            Self::ListRunningPrograms => "List running programs",
            Self::SetGameRecording { .. } => "Record a game",
        }
    }
}

/// What the recorder tells the app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "body")]
pub enum Notice {
    /// The recorder's state, sent on [`Command::QueryStatus`] and whenever it changes.
    Status {
        state: RecorderState,
        stats: PipelineStats,
        health: Vec<HealthIssue>,
        /// The recorder's build version (`CARGO_PKG_VERSION`); the app restarts a recorder
        /// whose version differs from its own.
        version: String,
        /// Every running game, the one `state` is about first
        /// (`bsp_model::control::PipelineStatus::running`). A recorder from before several games
        /// at once sends none, which reads as an empty list.
        #[serde(default)]
        running: Vec<RunningGame>,
        /// A remembered game the user switched off whose window the recorder sees
        /// (`bsp_model::control::PipelineStatus::switched_off`): it records nothing, and the
        /// tray and the quick settings offer to record it. An older recorder sends none.
        #[serde(default)]
        switched_off: Option<GameId>,
    },
    /// A clip or recording was written; its sidecar sits next to `video_path`.
    ClipSaved {
        id: ClipId,
        video_path: PathBuf,
    },
    AudioDevices(Vec<DeviceInfo>),
    Gpus(Vec<GpuInfo>),
    /// The detected games the recorder remembers, with the user's switches from the tray: the
    /// answer to [`Command::ListDetectedGames`], and sent to every app whenever the list changes,
    /// so the app names them.
    DetectedGames(Vec<DetectedGame>),
    /// What each game integration does now (`bsp_model::game` module `integration`): the answer
    /// to [`Command::ListIntegrations`], and sent to every app whenever an entry changed (a state
    /// or a last event), at most once a second.
    Integrations(Vec<GameIntegration>),
    /// The microphone's level while a [`Command::MeterMicrophone`] holds the meter, at most 20 a
    /// second, to every app.
    MicLevel(MicLevel),
    /// The answer to [`Command::AddGame`], to the asking app only: the id of the game the program
    /// file belongs to, added now, remembered before or listed in the catalog. A game added now
    /// is already in the [`Notice::DetectedGames`] that came before it.
    GameAdded(GameId),
    /// The keyboards with analog keys the recorder found and what it does with each:
    /// the answer to [`Command::ListAnalogKeyboards`], and sent to every app whenever the list
    /// or a state changes. An empty list is none found.
    AnalogKeyboards(Vec<AnalogKeyboard>),
    /// The answer to [`Command::ListRunningPrograms`], to the asking apps only: every program
    /// that draws with the GPU right now and shows a window with a title, the one that drew the
    /// most first. An empty list is none found.
    RunningPrograms(Vec<RunningProgram>),
    /// A command could not be carried out; `what` is [`Command::label`] or `"Unknown command"`.
    CommandFailed {
        what: String,
        reason: String,
    },
}

/// One program of [`Notice::RunningPrograms`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningProgram {
    /// The full path of its program file, what [`Command::AddGame`] takes.
    pub path: PathBuf,
    /// Its window's title, else its file stem.
    pub name: String,
}

#[cfg(test)]
mod tests {
    use bsp_model::control::{AnalogState, CodecSupport, EncodeSupport, FullChroma};
    use bsp_model::game::{Discovery, GameSource, GameStore, SourceState, SourceStatus};
    use bsp_model::time::WallTime;
    use bsp_model::units::ByteSize;

    use super::*;
    use crate::frame::{FrameDecoder, encode};

    fn round_trip<T>(message: &T) -> T
    where
        T: Serialize + serde::de::DeserializeOwned,
    {
        let frame = encode(message).unwrap();
        let mut decoder = FrameDecoder::new();
        decoder.push(&frame);
        decoder.next_message::<T>().unwrap().unwrap()
    }

    #[test]
    fn every_command_round_trips_through_a_frame() {
        let commands = [
            Command::SaveClip { length: Some(TimeSpan::from_secs(30)) },
            Command::SaveClip { length: None },
            Command::ToggleReplayBuffer,
            Command::ToggleRecording,
            Command::Bookmark,
            Command::ReloadSettings,
            Command::QueryStatus,
            Command::ListAudioDevices,
            Command::ListGpus,
            Command::Shutdown,
            Command::ListDetectedGames,
            Command::ListIntegrations,
            Command::MeterMicrophone { device: None },
            Command::MeterMicrophone { device: Some("{0.0.1.00000000}.{mic}".to_owned()) },
            Command::AddGame { path: PathBuf::from(r"D:\Games\Hollow Knight\hollow_knight.exe") },
            Command::ListAnalogKeyboards,
            Command::ListRunningPrograms,
            Command::SetGameRecording { game: GameId::new("larp"), record: true },
        ];
        for command in commands {
            assert_eq!(round_trip(&command), command, "{command:?}");
        }
    }

    fn running(game: &str, parked: bool) -> RunningGame {
        RunningGame { game: GameId::new(game), pid: 40, buffering: true, parked }
    }

    #[test]
    fn every_notice_round_trips_through_a_frame() {
        let notices = [
            Notice::Status {
                state: RecorderState::Recording {
                    game: GameId::new("cs2"),
                    buffering: true,
                    elapsed: TimeSpan::from_secs(90),
                },
                stats: PipelineStats {
                    frames_captured: 12,
                    frames_dropped: 1,
                    ..PipelineStats::default()
                },
                health: vec![HealthIssue::GsiPortInUse { port: 52_317 }, HealthIssue::BlackCapture],
                version: "0.1.0".to_owned(),
                running: vec![running("cs2", false), running("the-finals", true)],
                switched_off: Some(GameId::new("larp")),
            },
            Notice::ClipSaved {
                id: ClipId::from_u128(0xabc),
                video_path: PathBuf::from(
                    r"C:\Clips\cs2\Counter-Strike 2 2026-11-06 21-30-15 Clip.mp4",
                ),
            },
            Notice::AudioDevices(vec![DeviceInfo {
                id: "{0.0.1.00000000}.{guid}".to_owned(),
                name: "Microphone (USB Audio)".to_owned(),
                is_default: true,
            }]),
            Notice::Gpus(vec![GpuInfo {
                luid: 0x1_0000_be3f,
                name: "NVIDIA GeForce RTX 5090".to_owned(),
                dedicated_memory: ByteSize::from_gib(32),
                driver: 0x0020_0000_000f_1a2d,
                is_default: true,
                encode: EncodeSupport {
                    av1: CodecSupport::TenBit,
                    hevc: CodecSupport::TenBit,
                    h264: CodecSupport::EightBit,
                    full_chroma: FullChroma { hevc: CodecSupport::TenBit, ..FullChroma::default() },
                    ..EncodeSupport::default()
                },
            }]),
            Notice::CommandFailed { what: "Save clip".to_owned(), reason: "no game".to_owned() },
            Notice::MicLevel(MicLevel::from_peak(0.1)),
            Notice::GameAdded(GameId::new("Hollow-Knight")),
            Notice::DetectedGames(vec![DetectedGame {
                id: GameId::new("FPSAimTrainer"),
                name: "FPSAimTrainer".to_owned(),
                found: Discovery::Store(GameStore::Steam),
                executables: vec!["FPSAimTrainer-Win64-Shipping.exe".to_owned()],
                first_seen: WallTime::from_unix_millis(1_794_000_000_000),
                last_seen: WallTime::from_unix_millis(1_794_056_400_000),
                record: false,
                judged: true,
                misses: 0,
            }]),
            Notice::Integrations(vec![
                GameIntegration {
                    game: GameId::new("the-finals"),
                    auto_clips: true,
                    sources: vec![SourceStatus {
                        source: GameSource::ScreenRules,
                        state: SourceState::Problem { reason: "the detector stopped".to_owned() },
                        last_event: Some(WallTime::from_unix_millis(1_794_056_400_000)),
                    }],
                },
                GameIntegration {
                    game: GameId::new("cs2"),
                    auto_clips: false,
                    sources: vec![SourceStatus {
                        source: GameSource::LocalApiPush,
                        state: SourceState::PortInUse { port: 52_317 },
                        last_event: None,
                    }],
                },
            ]),
        ];
        for notice in notices {
            assert_eq!(round_trip(&notice), notice, "{notice:?}");
        }
    }

    #[test]
    fn the_analog_keyboards_round_trip_through_a_frame_found_or_not() {
        let found = Notice::AnalogKeyboards(vec![
            AnalogKeyboard { name: "Wooting 80HE".to_owned(), state: AnalogState::Live },
            AnalogKeyboard {
                name: "Razer Huntsman V3 Pro".to_owned(),
                state: AnalogState::NotRead,
            },
        ]);
        for notice in [Notice::AnalogKeyboards(Vec::new()), found] {
            assert_eq!(round_trip(&notice), notice, "{notice:?}");
        }
    }

    #[test]
    fn the_running_programs_round_trip_through_a_frame_found_or_not() {
        let found = Notice::RunningPrograms(vec![
            RunningProgram {
                path: PathBuf::from(r"D:\Games\Fortnite\FortniteClient-Win64-Shipping.exe"),
                name: "Fortnite".to_owned(),
            },
            RunningProgram {
                path: PathBuf::from(r"C:\Tools\viewer.exe"),
                name: "viewer".to_owned(),
            },
        ]);
        for notice in [Notice::RunningPrograms(Vec::new()), found] {
            assert_eq!(round_trip(&notice), notice, "{notice:?}");
        }
        let json = serde_json::to_string(&Command::ListRunningPrograms).unwrap();
        assert_eq!(json, r#"{"type":"list_running_programs"}"#);
        let one = RunningProgram { path: PathBuf::from(r"C:\g.exe"), name: "g".to_owned() };
        let json = serde_json::to_string(&Notice::RunningPrograms(vec![one])).unwrap();
        assert_eq!(json, r#"{"type":"running_programs","body":[{"path":"C:\\g.exe","name":"g"}]}"#);
    }

    /// An older recorder's status names no running games and no switched-off game: it
    /// still reads, with none.
    #[test]
    fn a_status_without_running_games_reads_as_none_and_the_field_has_its_wire_names() {
        let status = Notice::Status {
            state: RecorderState::Buffering { game: GameId::new("cs2") },
            stats: PipelineStats::default(),
            health: Vec::new(),
            version: "0.1.0".to_owned(),
            running: Vec::new(),
            switched_off: None,
        };
        let mut old = serde_json::to_value(&status).unwrap();
        let body = old["body"].as_object_mut().unwrap();
        assert!(body.remove("running").is_some(), "{body:?}");
        assert!(body.remove("switched_off").is_some(), "{body:?}");
        assert!(!body.contains_key("running"));
        assert_eq!(serde_json::from_value::<Notice>(old).unwrap(), status);
        let game =
            RunningGame { game: GameId::new("cs2"), pid: 40, buffering: false, parked: true };
        assert_eq!(
            serde_json::to_string(&game).unwrap(),
            r#"{"game":"cs2","pid":40,"buffering":false,"parked":true}"#
        );
    }

    #[test]
    fn the_wire_shape_is_adjacently_tagged_snake_case() {
        let json = serde_json::to_string(&Command::SaveClip { length: None }).unwrap();
        assert_eq!(json, r#"{"type":"save_clip","body":{"length":null}}"#);
        let json = serde_json::to_string(&Notice::AudioDevices(Vec::new())).unwrap();
        assert_eq!(json, r#"{"type":"audio_devices","body":[]}"#);
        let json = serde_json::to_string(&Notice::Integrations(Vec::new())).unwrap();
        assert_eq!(json, r#"{"type":"integrations","body":[]}"#);
        let json = serde_json::to_string(&Command::ListIntegrations).unwrap();
        assert_eq!(json, r#"{"type":"list_integrations"}"#);
        let unit: Command = serde_json::from_str(r#"{"type":"shutdown"}"#).unwrap();
        assert_eq!(unit, Command::Shutdown);
        let json = serde_json::to_string(&Notice::MicLevel(MicLevel::from_peak(1.0))).unwrap();
        assert_eq!(json, r#"{"type":"mic_level","body":100}"#);
        let json = serde_json::to_string(&Notice::GameAdded(GameId::new("Hades"))).unwrap();
        assert_eq!(json, r#"{"type":"game_added","body":"Hades"}"#);
        let json = serde_json::to_string(&Command::ListAnalogKeyboards).unwrap();
        assert_eq!(json, r#"{"type":"list_analog_keyboards"}"#);
        let keyboard =
            AnalogKeyboard { name: "Wooting 60HE".to_owned(), state: AnalogState::AskedOnly };
        let json = serde_json::to_string(&Notice::AnalogKeyboards(vec![keyboard])).unwrap();
        assert_eq!(
            json,
            r#"{"type":"analog_keyboards","body":[{"name":"Wooting 60HE","state":"asked_only"}]}"#
        );
    }
}
