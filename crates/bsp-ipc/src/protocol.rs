//! The messages of the recorder's pipe: [`Command`] from the app (and the storages, which only
//! ask for the status), [`Notice`] from the recorder, as serde JSON inside the frames of
//! [`crate::frame`]. [`Protocol`] ties a pipe's two message types together, so the server and the
//! client serve this pipe ([`RecorderPipe`]) and a storage's ([`crate::StoragePipe`]) alike.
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
//! [`Command::ListRunningPrograms`], [`Command::SetGameRecording`], [`Command::TestCodecs`] and
//! [`Command::HostRuns`] with a failure as well. Its
//! [`Notice::Integrations`] still lists event kinds per source, which the app reads over: a
//! game's kinds are its declarations (`bsp-games`), not part of the status. Its
//! [`Notice::Status`] lists no running games and names no switched-off game; the fields read as
//! empty.
//!
//! - [`export`]: what the app and an export worker tell each other, over the worker's standard
//!   streams, not this pipe.
//! - [`media`]: the same between the add-on host and a worker that makes something from clips.

pub mod export;
pub mod media;

use std::fmt;
use std::path::PathBuf;

use bsp_i18n::{Text, t, text};
use bsp_model::control::{
    AnalogKeyboard, DeviceInfo, GpuInfo, MicLevel, PipelineCommand, RunningGame,
};
use bsp_model::game::{DetectedGame, GameId, GameIntegration};
use bsp_model::ids::{ClipId, RecordingId};
use bsp_model::settings::{GpuChoice, HotkeyAction};
use bsp_model::stats::{HealthIssue, PipelineStats, RecorderState};
use bsp_model::time::TimeSpan;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::frame::Body;

/// The messages of one pipe: what its clients send, what its server sends, and the server's
/// answer to a message it cannot decode.
pub trait Protocol: 'static {
    type Command: Serialize + DeserializeOwned + Send + 'static;
    type Notice: Serialize + DeserializeOwned + Send + fmt::Debug + 'static;

    /// How its messages are written.
    const BODY: Body = Body::Json;
    /// Commands a client queues before [`crate::PipeClient::send`] refuses more; the default is
    /// our own limit.
    const COMMANDS: usize = 32;
    /// What the server does with a notice for a client that does not read: drop it once so many
    /// wait (the recorder never waits on the app, and its next status says it all), or keep every
    /// one (`None`), because each says something of its own.
    const NOTICES: Option<usize> = Some(crate::server::OUTBOX_CAPACITY);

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
        Notice::CommandFailed { what: t!("command.unknown").to_owned(), reason }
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
    /// Start a recording; nothing while one runs. The app sends what the user meant and never a
    /// toggle, which would do the opposite when the recorder is a step ahead.
    StartRecording,
    /// End this recording, the one the status showed ([`RecorderState::Recording`]); nothing when it
    /// is over already.
    StopRecording {
        id: RecordingId,
    },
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
    /// Test every codec again on the graphics card `gpu` (as the settings name it; `None` is the
    /// one that runs the games), also while a game runs: the user asked. The card comes with the
    /// command, because the settings file keeps the old one while a running game holds a change
    /// back. Every app gets [`Notice::Gpus`] with each step
    /// (`bsp_model::control::EncodeSupport::tests`); a test that cannot run answers
    /// [`Notice::CommandFailed`] to the asking app.
    TestCodecs {
        gpu: Option<GpuChoice>,
    },
    /// The app has a line to an add-on host that runs. While a game runs the recorder has one to it
    /// too, whether or not that game needs an add-on: add-ons hear of the game, and what they want
    /// recorded reaches the recorder. It starts none for that. It holds until the app leaves; the
    /// app says it again for every new host and every new recorder. Nothing is answered.
    HostRuns,
}

impl Command {
    /// The name of [`Self::ReloadSettings`], also for settings that did not read by themselves.
    pub const APPLY_SETTINGS: Text = text!("command.apply_settings");

    /// The name of the command for a failure message ("Save clip failed: ...").
    pub fn label(&self) -> &'static str {
        self.text().get()
    }

    /// Whether `what` of a [`Notice::CommandFailed`] names this command, in whatever language the
    /// recorder said it.
    pub fn is_named(&self, what: &str) -> bool {
        self.text().is(what)
    }

    const fn text(&self) -> Text {
        match self {
            Self::SaveClip { .. } => HotkeyAction::SaveClip.text(),
            Self::ToggleReplayBuffer => HotkeyAction::ToggleReplayBuffer.text(),
            Self::StartRecording | Self::StopRecording { .. } => {
                HotkeyAction::ToggleRecording.text()
            }
            Self::Bookmark => HotkeyAction::Bookmark.text(),
            Self::ReloadSettings => Self::APPLY_SETTINGS,
            Self::QueryStatus => text!("command.status"),
            Self::ListAudioDevices => text!("command.audio_devices"),
            Self::ListGpus => text!("command.gpus"),
            Self::Shutdown => text!("command.stop"),
            Self::ListDetectedGames => text!("command.detected_games"),
            Self::ListIntegrations => text!("command.integrations"),
            Self::MeterMicrophone { .. } => PipelineCommand::TEST_MICROPHONE,
            Self::AddGame { .. } => text!("command.add_game"),
            Self::ListAnalogKeyboards => text!("command.keyboards"),
            Self::ListRunningPrograms => text!("command.programs"),
            Self::SetGameRecording { .. } => text!("command.record_game"),
            Self::TestCodecs { .. } => text!("command.test_codecs"),
            Self::HostRuns => text!("command.host_runs"),
        }
    }
}

/// What the recorder tells the app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "body")]
#[expect(clippy::large_enum_variant, reason = "one is made, sent and gone")]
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
    /// The GPUs with their codecs: the answer to [`Command::ListGpus`], and sent to every app with
    /// each step of a codec test.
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
    use bsp_model::clip::AudioTrackKind;
    use bsp_model::settings::HotkeyAction;

    use super::*;

    /// Regression: a recorder up to 0.7.3 names the hotkey and the track in words, and it still
    /// runs when the app of an update starts; its status must read.
    #[test]
    fn the_issues_of_an_older_recorder_read_from_their_words() {
        let read = |json: &str| serde_json::from_str::<HealthIssue>(json).unwrap();
        assert_eq!(
            read(r#"{"issue":"hotkey_taken","action":"Save clip"}"#),
            HealthIssue::HotkeyTaken { action: HotkeyAction::SaveClip }
        );
        assert_eq!(
            read(r#"{"issue":"audio_device_lost","track":"Other apps"}"#),
            HealthIssue::AudioDeviceLost { track: AudioTrackKind::System }
        );
    }

    /// An older recorder's status names no running games and no switched-off game: it
    /// still reads, with none.
    #[test]
    fn a_status_without_running_games_reads_as_none() {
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
        assert_eq!(serde_json::from_value::<Notice>(old).unwrap(), status);
    }

    /// A new app must still be able to stop an old recorder after an update.
    #[test]
    fn a_shutdown_without_a_body_decodes() {
        let unit: Command = serde_json::from_str(r#"{"type":"shutdown"}"#).unwrap();
        assert_eq!(unit, Command::Shutdown);
    }
}
