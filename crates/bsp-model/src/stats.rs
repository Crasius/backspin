//! The recorder's state and health as the tray and the app show them (PL-09). `bsp-engine` fills
//! [`PipelineStats`]; `bsp-ipc` carries it; nothing here is computed on the hot path.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::clip::{AudioTrackKind, VideoCodec};
use crate::game::GameId;
use crate::ids::RecordingId;
use crate::settings::HotkeyAction;
use crate::time::TimeSpan;
use crate::units::ByteSize;

/// What the recorder is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum RecorderState {
    /// No game runs; the game watcher waits.
    #[default]
    WaitingForGame,
    /// A game runs, the replay buffer is off.
    Idle { game: GameId },
    /// A game runs and the replay buffer fills.
    Buffering { game: GameId },
    /// A long recording runs (the replay buffer may run too).
    Recording { game: GameId, id: RecordingId, buffering: bool, elapsed: TimeSpan },
}

impl RecorderState {
    /// The recording that runs.
    pub const fn recording(&self) -> Option<RecordingId> {
        if let Self::Recording { id, .. } = self { Some(*id) } else { None }
    }

    pub fn game(&self) -> Option<&GameId> {
        match self {
            Self::WaitingForGame => None,
            Self::Idle { game } | Self::Buffering { game } | Self::Recording { game, .. } => {
                Some(game)
            }
        }
    }
}

/// A problem the user must see (PL-09); each one names its fix in the UI (rule `ui`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "issue")]
pub enum HealthIssue {
    /// No new frame for this long while the game window is visible.
    StuckCapture {
        for_span: TimeSpan,
    },
    /// Captured frames are a single colour (black capture).
    BlackCapture,
    /// The game runs elevated, so hotkeys and capture from a normal process fail (UIPI).
    GameElevated,
    /// The game runs in exclusive fullscreen, which Windows.Graphics.Capture cannot see.
    ExclusiveFullscreen,
    EncoderFailed {
        detail: String,
    },
    /// The session's GPU does not encode the codec the settings ask for, so it records `used`
    /// (`bsp_model::control::EncodeSupport::resolve`). A note, not a failure: the
    /// recording runs. The fix: choose a codec the GPU offers, which the settings then list.
    CodecFallback {
        wanted: VideoCodec,
        used: VideoCodec,
        /// The GPU offers `wanted`, but the codec test found it broken (`crate::control::codec_test`):
        /// nothing to choose, a driver that fixes it brings it back. An older recorder knows no
        /// such test.
        #[serde(default)]
        broken: bool,
    },
    /// The settings mark sharper regions, but the session's encoder takes no QP delta map for
    /// `codec` on this GPU, so the picture is encoded evenly. A note, not a failure:
    /// the recording runs. The fix: another codec, or no regions.
    SharpRegionsOff {
        codec: VideoCodec,
    },
    /// The settings ask for 4:4:4, but the session records 4:2:0. A note, not a
    /// failure: the recording runs.
    FullChromaOff {
        why: FullChromaBlock,
    },
    AudioDeviceLost {
        track: AudioTrackKind,
    },
    /// This Windows has no process loopback, so the game track records the whole PC sound and
    /// the other-apps track stays closed. A note, not a failure: the recording runs.
    /// No setting fixes it; a Windows with process loopback does.
    GameAudioWholeSystem,
    /// The disk of the clips folder is almost full.
    DiskLow {
        free: ByteSize,
    },
    /// The drive of the replay buffer (SSD mode) fell behind, and the buffer gave up footage that
    /// waited for it. Shown while the hole is in the buffer: clips over it end or begin there.
    /// The fix: keep the replay buffer in RAM, or on a drive that is not busy.
    BufferDriveBehind {
        /// How much is missing.
        lost: TimeSpan,
    },
    /// The port of the push integrations' listener (`IntegrationSettings::gsi_port`, one for every
    /// Game State Integration) is taken by another program.
    GsiPortInUse {
        port: u16,
    },
    /// The running game's push integration is installed, but the game sent nothing: it reads its
    /// config file only when it starts, so a game that ran before the file was written posts
    /// nothing until it restarts (`bsp_engine` module `gsi`, Silent). The fix: restart the game,
    /// with its launch option (its integration crate's `GsiDef::launch_option`) set.
    IntegrationSilent {
        game: GameId,
    },
    /// A hotkey could not be registered because another program owns it.
    HotkeyTaken {
        action: HotkeyAction,
    },
    /// The clips folder could not be written (its drive is gone, or the folder cannot be
    /// created), so the last clip went to the fallback folder in the local data folder
    /// (`bsp_store::AppPaths::fallback_clips_dir`); nothing moves it back on its own. The fix:
    /// connect the drive or choose another clips folder, and move the clips over by hand.
    ClipsFolderUnavailable {
        folder: PathBuf,
        fallback: PathBuf,
    },
}

impl HealthIssue {
    /// Whether the issue only tells what the recorder did instead of what was asked, with the
    /// recording running: the activity log and the setting's row say it, the tray icon and the
    /// app's problem bar do not.
    pub const fn is_note(&self) -> bool {
        matches!(
            self,
            Self::CodecFallback { .. }
                | Self::SharpRegionsOff { .. }
                | Self::FullChromaOff { .. }
                | Self::GameAudioWholeSystem
        )
    }
}

/// Why a session that was asked for 4:4:4 records 4:2:0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "codec")]
pub enum FullChromaBlock {
    /// The session's codec has no 4:4:4 that this GPU both encodes and plays in hardware. The
    /// fix: a codec that has, which the settings name.
    Codec(VideoCodec),
    /// The app's player has not said yet what this GPU's decoder plays with this driver. The
    /// fix: open Backspin once; the next session records 4:4:4.
    PlaybackUnknown,
    /// The GPU cannot write the 4:4:4 picture the encoder reads.
    Conversion,
}

/// Counters per stage since the pipeline started (PL-02). All counters only grow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineStats {
    pub frames_captured: u64,
    /// Frames the pacer repeated to hold the constant rate (PL-05).
    pub frames_duplicated: u64,
    /// Frames the pacer dropped because they arrived faster than the rate.
    pub frames_paced_out: u64,
    /// Frames lost because the encoder queue was full (PL-02); must stay 0.
    pub frames_dropped: u64,
    pub frames_encoded: u64,
    /// Deepest encoder input queue seen (budget: 2, PL-07).
    pub encoder_queue_max: u32,
    /// Mean GPU time of the conversion pass in microseconds (budget: 300, PL-07).
    pub convert_gpu_us: u32,
    /// Mean encoder latency (submit to packet) in microseconds.
    pub encode_latency_us: u32,
    pub audio_glitches: u64,
    /// What the replay buffer holds now.
    pub buffer_span: TimeSpan,
    pub buffer_bytes: ByteSize,
    /// The replay buffer's SSD mode, counted since the recording session started (a
    /// new session, after a settings change, starts them over): blocks written to its file;
    /// closed blocks kept in RAM because the disk was behind, had no free slot or failed a
    /// write (the engine logs a failed write); of these, the times no slot was free; the mean
    /// and the slowest write in microseconds. Five `u32`s and no more: `bsp_ipc`'s
    /// `Notice::Status` carries these stats, and clippy's `large_enum_variant` bound leaves its
    /// largest variant 16 bytes for them (measured: 192 bytes of fields before them).
    pub buffer_blocks_spilled: u32,
    pub buffer_blocks_kept_in_ram: u32,
    pub buffer_slots_exhausted: u32,
    pub buffer_spill_write_us: u32,
    pub buffer_spill_write_max_us: u32,
    pub clips_saved: u64,
    pub detector_events: u64,
    /// Mean GPU time of the detector's region pass in microseconds (budget: 100 per pass,
    /// DT-04).
    pub detect_gpu_us: u32,
    /// The slowest detector tick of the last second in microseconds, wall time (budget: 200 for
    /// every tick, DT-04).
    pub detect_tick_us: u32,
    /// Detector results lost: region-pass read-backs overwritten before the CPU read them, and
    /// events dropped because the control channel was full (PL-02); must stay 0.
    pub detector_results_lost: u64,
}
