//! The health state (PL-09): the issues the user must see now, decided from what the control
//! thread gathers once a second, and the bounded restarts of the encoder and the capture. Pure, so
//! the tests drive it with chosen inputs and times. Thresholds are our own.
//!
//! - **Stuck capture.** The target is visible and no frame arrived for [`STUCK_AFTER`] (counted
//!   from the session start until the first frame). A minimised or hidden window delivers no
//!   frames by design, so it never counts as stuck. WGC hands over a frame only when the item's
//!   content changed, so a window that stops drawing also delivers nothing (in the
//!   frozen phase of `crate::e2e_health_tests` a window that stopped presenting raised
//!   `StuckCapture` 4.0 s after its last present). The
//!   stuck rule covers both, and frozen content that is still drawn arrives as frames, which no
//!   rule flags. A frame of which no part may be shown, a window's dragged to another shape
//!   (`bsp_capture`'s `size`), is a frame that arrived.
//! - **Black capture.** The checked frames (`frame::content`, at most 2 Hz) have been one colour
//!   for [`BLACK_AFTER`] of their own time while the target is visible. A stuck capture is never
//!   also black: a capture that delivered black frames and then stopped is stuck. The first
//!   checked frame with content clears it at the next tick.
//! - **Exclusive fullscreen.** A stuck or black capture is shown as `ExclusiveFullscreen` while
//!   the shell reports a full-screen exclusive-mode Direct3D application and the game's window is
//!   the foreground window (`bsp_capture::exclusive_fullscreen`): DWM does not compose such a
//!   window, so WGC sees nothing new. The signal only explains a failing capture; a game
//!   that runs exclusive but captures fine raises nothing.
//! - **Rebuild.** [`HealthMonitor::rebuild_due`]: a stuck or black capture is rebuilt (same
//!   target, same device, same sink) once its issue has stood for [`REBUILD_AFTER`], again
//!   [`REBUILD_AFTER`] after each rebuild, at most [`MAX_RESTARTS`] times within
//!   [`REBUILD_WINDOW`]. The issue stays shown throughout and after the budget is spent; a
//!   capture explained by exclusive fullscreen is not rebuilt, since a new session cannot see it
//!   either.
//! - **Encoder.** [`RestartBudget`]: after a runtime error the video thread reopens the encoder
//!   with the same configuration, at most [`MAX_RESTARTS`] times within [`RESTART_WINDOW`]. An
//!   open that fails, or a spent budget, raises `EncoderFailed` until an open succeeds.
//! - **Audio.** A track whose device is lost raises `AudioDeviceLost` with the track
//!   while bsp-audio retries; lost chunks are glitches in the statistics, not an issue. A game
//!   track that fell back to the whole PC sound raises the note `GameAudioWholeSystem` for as
//!   long as it runs (`crate::audio`, Whole-system fallback).
//! - **Disk, push port, elevation.** Passed through as measured. `GsiPortInUse` is the one
//!   listener's port, shared by every installed push integration (`crate::gsi`); a failure of
//!   one integration (its game not found, its file not written) is a `CommandFailed` under the
//!   integration's label, not an issue. So is a poll source's failure (`crate::poll`): its API is
//!   missing until a match loads, which is no issue, and anything else is reported once.
//! - **Replay buffer's drive.** `BufferDriveBehind` for as long as the buffer has holes its drive
//!   caused (`crate::ring::spill`, A drive that falls behind); it leaves with the last of them.
//! - **Silent integrations.** Passed through as `crate::gsi` decides them (module doc, Silent):
//!   `IntegrationSilent` when the running game's installed push integration sent nothing.
//! - **Clips folder.** Passed through from the disk thread's reports, not from the tick's inputs:
//!   a clip saved into the fallback folder raises `ClipsFolderUnavailable`, the next clip saved
//!   into the clips folder clears it ([`HealthMonitor::set_clips_folder`]); every tick keeps what
//!   the last report set.
//! - **Changes.** [`HealthMonitor::update`] reports a change when an issue comes or goes, not when
//!   a measured value inside one moves (the stuck span, the free bytes), so `StatusChanged` fires
//!   on transitions only.

use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::game::GameId;
use bsp_model::stats::{FullChromaBlock, HealthIssue};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::ByteSize;

use crate::frame::encode::Fallback;

pub(crate) const STUCK_AFTER: TimeSpan = TimeSpan::from_secs(3);
/// One colour for this long is a black capture: our own, long enough for a fade, a loading
/// screen or a cut scene's black between shots.
pub(crate) const BLACK_AFTER: TimeSpan = TimeSpan::from_secs(10);
pub(crate) const MAX_RESTARTS: usize = 3;
pub(crate) const RESTART_WINDOW: TimeSpan = TimeSpan::from_secs(60);
/// A failing capture is rebuilt after its issue stood this long: our own.
pub(crate) const REBUILD_AFTER: TimeSpan = TimeSpan::from_secs(2);
/// The window of the capture's rebuild budget: our own, wider than the encoder's, since a window
/// that stops drawing stays "stuck" for as long as it shows the same picture.
pub(crate) const REBUILD_WINDOW: TimeSpan = TimeSpan::from_secs(300);

/// The running capture as health sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CaptureHealth {
    pub(crate) visible: bool,
    /// The stamp of the newest frame, shown or not, or the session start before the first one.
    pub(crate) last_frame: Timestamp,
    /// How long the checked frames have been one colour (`frame::content::ContentWatch`).
    pub(crate) uniform_for: Option<TimeSpan>,
}

impl CaptureHealth {
    /// The capture's issue at `now`: stuck before black (module doc).
    pub(crate) fn issue(&self, now: Timestamp) -> Option<HealthIssue> {
        if !self.visible {
            return None;
        }
        let silent = now.since(self.last_frame);
        if silent >= STUCK_AFTER {
            return Some(HealthIssue::StuckCapture { for_span: silent });
        }
        self.uniform_for
            .is_some_and(|span| span >= BLACK_AFTER)
            .then_some(HealthIssue::BlackCapture)
    }
}

/// Everything one health tick looks at.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct HealthInputs<'a> {
    pub(crate) now: Timestamp,
    pub(crate) capture: Option<CaptureHealth>,
    /// The exclusive-fullscreen signal for the game's window (module doc); asked only while the
    /// capture has an issue.
    pub(crate) exclusive_fullscreen: bool,
    pub(crate) game_elevated: bool,
    pub(crate) encoder_failure: Option<&'a str>,
    /// While the session records another codec than the settings ask for (`crate::frame::encode`,
    /// Codec).
    pub(crate) codec_fallback: Option<Fallback>,
    /// The codec of a session that encodes evenly although the settings mark sharper regions.
    pub(crate) regions_off: Option<VideoCodec>,
    /// Why a session asked for 4:4:4 records 4:2:0 (`crate::frame::encode`, 4:4:4).
    pub(crate) full_chroma_off: Option<FullChromaBlock>,
    pub(crate) lost_audio: &'a [AudioTrackKind],
    /// The game track records the whole PC sound (`crate::audio::AudioTracks::game_whole_system`).
    pub(crate) game_audio_whole_system: bool,
    /// The free space of the clips volume when it is below the threshold.
    pub(crate) disk_low: Option<ByteSize>,
    /// What the replay buffer lost to its drive, while the holes are in it
    /// (`bsp_ring::ReplayRing::given_up`).
    pub(crate) buffer_lost: Option<TimeSpan>,
    pub(crate) gsi_port_in_use: Option<u16>,
    /// The running game, when its installed push integration sent nothing
    /// (`crate::gsi::Gsi::silent`).
    pub(crate) silent_integration: Option<&'a GameId>,
}

#[derive(Debug, Default)]
pub(crate) struct HealthMonitor {
    issues: Vec<HealthIssue>,
    rebuild: CaptureRebuild,
    /// `ClipsFolderUnavailable` as the last clip's save left it (module doc, Clips folder).
    clips_folder: Option<HealthIssue>,
}

impl HealthMonitor {
    pub(crate) fn issues(&self) -> &[HealthIssue] {
        &self.issues
    }

    /// The clips folder's issue as the last saved clip found it; the next update shows it.
    pub(crate) fn set_clips_folder(&mut self, issue: Option<HealthIssue>) {
        self.clips_folder = issue;
    }

    /// Re-decides the issues; `true` when one came or went.
    pub(crate) fn update(&mut self, inputs: &HealthInputs<'_>) -> bool {
        let mut issues = Vec::with_capacity(self.issues.len().max(2));
        if let Some(issue) = inputs.capture.and_then(|capture| capture.issue(inputs.now)) {
            let explained = inputs.exclusive_fullscreen;
            issues.push(if explained { HealthIssue::ExclusiveFullscreen } else { issue });
        }
        if inputs.game_elevated {
            issues.push(HealthIssue::GameElevated);
        }
        if let Some(detail) = inputs.encoder_failure {
            issues.push(HealthIssue::EncoderFailed { detail: detail.to_owned() });
        }
        if let Some(Fallback { wanted, used, is_broken: broken }) = inputs.codec_fallback {
            issues.push(HealthIssue::CodecFallback { wanted, used, broken });
        }
        if let Some(codec) = inputs.regions_off {
            issues.push(HealthIssue::SharpRegionsOff { codec });
        }
        if let Some(why) = inputs.full_chroma_off {
            issues.push(HealthIssue::FullChromaOff { why });
        }
        for track in inputs.lost_audio {
            issues.push(HealthIssue::AudioDeviceLost { track: *track });
        }
        if inputs.game_audio_whole_system {
            issues.push(HealthIssue::GameAudioWholeSystem);
        }
        if let Some(free) = inputs.disk_low {
            issues.push(HealthIssue::DiskLow { free });
        }
        if let Some(lost) = inputs.buffer_lost {
            issues.push(HealthIssue::BufferDriveBehind { lost });
        }
        if let Some(port) = inputs.gsi_port_in_use {
            issues.push(HealthIssue::GsiPortInUse { port });
        }
        if let Some(game) = inputs.silent_integration {
            issues.push(HealthIssue::IntegrationSilent { game: game.clone() });
        }
        issues.extend(self.clips_folder.clone());
        let changed = issues.len() != self.issues.len()
            || issues.iter().zip(&self.issues).any(|(new, old)| !same_issue(new, old));
        self.issues = issues;
        changed
    }

    /// Whether the capture is to be rebuilt now, after [`Self::update`] at `now` (module doc,
    /// Rebuild); a `true` takes one rebuild from the budget.
    pub(crate) fn rebuild_due(&mut self, now: Timestamp) -> bool {
        let failing = self.issues.iter().any(|issue| {
            matches!(issue, HealthIssue::StuckCapture { .. } | HealthIssue::BlackCapture)
        });
        self.rebuild.due(now, failing)
    }
}

/// The same issue, measured values aside.
fn same_issue(a: &HealthIssue, b: &HealthIssue) -> bool {
    match (a, b) {
        (HealthIssue::StuckCapture { .. }, HealthIssue::StuckCapture { .. })
        | (HealthIssue::DiskLow { .. }, HealthIssue::DiskLow { .. })
        | (HealthIssue::BufferDriveBehind { .. }, HealthIssue::BufferDriveBehind { .. }) => true,
        _ => a == b,
    }
}

/// When a failing capture is rebuilt (module doc, Rebuild).
#[derive(Debug)]
struct CaptureRebuild {
    budget: RestartBudget,
    /// Since when the capture has failed without a break.
    failing_since: Option<Timestamp>,
    last: Option<Timestamp>,
}

impl Default for CaptureRebuild {
    fn default() -> Self {
        Self { budget: RestartBudget::within(REBUILD_WINDOW), failing_since: None, last: None }
    }
}

impl CaptureRebuild {
    fn due(&mut self, now: Timestamp, failing: bool) -> bool {
        if !failing {
            self.failing_since = None;
            return false;
        }
        let since = *self.failing_since.get_or_insert(now);
        let from = self.last.map_or(since, |last| last.max(since));
        if now.since(from) < REBUILD_AFTER || !self.budget.take(now) {
            return false;
        }
        self.last = Some(now);
        true
    }
}

/// A restart allowance: at most [`MAX_RESTARTS`] within a window (module doc, Encoder and
/// Rebuild).
#[derive(Clone, Debug)]
pub(crate) struct RestartBudget {
    recent: [Option<Timestamp>; MAX_RESTARTS],
    window: TimeSpan,
}

/// The encoder's: [`RESTART_WINDOW`].
impl Default for RestartBudget {
    fn default() -> Self {
        Self::within(RESTART_WINDOW)
    }
}

impl RestartBudget {
    /// At most [`MAX_RESTARTS`] within `window`.
    pub(crate) const fn within(window: TimeSpan) -> Self {
        Self { recent: [None; MAX_RESTARTS], window }
    }

    /// Takes one restart at `now`; `false` when [`MAX_RESTARTS`] were taken within the window.
    pub(crate) fn take(&mut self, now: Timestamp) -> bool {
        let window = self.window;
        let expired = |at: &Option<Timestamp>| at.is_none_or(|at| now.since(at) >= window);
        let Some(slot) = self.recent.iter_mut().find(|at| expired(at)) else { return false };
        *slot = Some(now);
        true
    }
}

/// Tries of a device rebuild at most, our own: with [`REBUILD_FIRST_WAIT`] doubling up to
/// [`REBUILD_MAX_WAIT`] the last one runs about 2 min after the loss, which outlasts a TDR (2 s
/// by default \[docs: TDR registry keys\]) and leaves a driver update its installer's restarts.
pub(crate) const REBUILD_TRIES: u32 = 10;
/// The wait between the first and the second try, our own; each later wait doubles.
pub(crate) const REBUILD_FIRST_WAIT: TimeSpan = TimeSpan::from_millis(500);
/// The longest wait between two tries, our own.
pub(crate) const REBUILD_MAX_WAIT: TimeSpan = TimeSpan::from_secs(30);

/// What a lost device's rebuild does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RebuildStep {
    /// The next try is not due yet.
    Wait,
    /// Rebuild the device and the video stages now.
    Try,
    /// [`REBUILD_TRIES`] failed; the issue stays until the session restarts.
    GiveUp,
}

/// The rebuild of a device lost at `lost_at`, after `tries` failed tries, at `now`: the first
/// try at once, then after [`REBUILD_FIRST_WAIT`], doubling up to [`REBUILD_MAX_WAIT`], at most
/// [`REBUILD_TRIES`] in all (the control thread's wake, at most 250 ms, adds its delay).
pub(crate) fn device_rebuild(lost_at: Timestamp, tries: u32, now: Timestamp) -> RebuildStep {
    if tries >= REBUILD_TRIES {
        return RebuildStep::GiveUp;
    }
    let (mut due, mut wait) = (lost_at, REBUILD_FIRST_WAIT);
    for _ in 0..tries {
        due = due + wait;
        wait = (wait + wait).min(REBUILD_MAX_WAIT);
    }
    if now >= due { RebuildStep::Try } else { RebuildStep::Wait }
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
