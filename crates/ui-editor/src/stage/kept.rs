//! What the stage keeps across clips and the app keeps across starts in its UI state file: the
//! level of each kind of sound track ([`TrackLevel`]) and what the user hears and how fast it plays
//! ([`Playback`]).

use bsp_model::clip::AudioTrackKind;
use serde::{Deserialize, Deserializer, Serialize};
use ui_player::{Listening, Speed};
use ui_theme::theme::tokens::viewer;

/// The level the user set for a kind of track; it carries over to the next clip, and the app keeps
/// it across starts in its UI state file (`Editor::levels`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackLevel {
    pub kind: AudioTrackKind,
    /// 0 to 1.
    #[serde(deserialize_with = "kept_volume")]
    pub volume: f32,
    pub muted: bool,
}

/// What the user hears and how fast it plays: the player's listening level and speed, and Trim's
/// "Snap to moments" and Loop. They carry over to the next clip, and the app keeps them across
/// starts in its UI state file (`Editor::playback`), with the width of the Viewer's panel.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playback {
    /// 0 to 1.
    #[serde(deserialize_with = "kept_volume")]
    pub volume: f32,
    pub muted: bool,
    /// In percent; a kept value that is no listed speed reads as the nearest one.
    #[serde(serialize_with = "speed_out", deserialize_with = "speed_in")]
    pub speed: Speed,
    /// Trim's handles snap to the moments; on unless the user turns it off.
    pub snap: bool,
    /// Trim plays its kept part round and round; off unless the user turns it on.
    pub loops: bool,
    /// The width of the Viewer's panel (`layout::PANEL_RANGE`).
    pub panel: f32,
}

impl Default for Playback {
    fn default() -> Self {
        let Listening { volume, muted } = Listening::default();
        Self { volume, muted, speed: Speed::NORMAL, snap: true, loops: false, panel: viewer::PANEL }
    }
}

impl Playback {
    /// Equal settings, the volume compared bit for bit like the zoom.
    pub fn same(self, other: Self) -> bool {
        self.volume.to_bits() == other.volume.to_bits()
            && self.muted == other.muted
            && self.speed == other.speed
            && self.snap == other.snap
            && self.loops == other.loops
            && self.panel.to_bits() == other.panel.to_bits()
    }
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's `serialize_with` takes a reference")]
fn speed_out<S: serde::Serializer>(speed: &Speed, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_u16(speed.percent())
}

fn speed_in<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Speed, D::Error> {
    Ok(Speed::nearest(u16::deserialize(deserializer)?))
}

/// A kept volume: one outside 0 to 1 reads as the nearest end, one that is no number as full
/// volume.
fn kept_volume<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    let volume = f32::deserialize(deserializer)?;
    Ok(if volume.is_finite() { volume.clamp(0.0, 1.0) } else { 1.0 })
}

/// Trim's "Snap to moments" and Loop ([`Playback::snap`], [`Playback::loops`]) as the stage
/// holds them.
#[derive(Clone, Copy, Debug)]
pub(super) struct TrimSwitches {
    pub(super) snaps: bool,
    pub(super) loops: bool,
}

impl Default for TrimSwitches {
    fn default() -> Self {
        let Playback { snap, loops, .. } = Playback::default();
        Self { snaps: snap, loops }
    }
}
