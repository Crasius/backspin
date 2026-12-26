//! The export presets: re-encoded copies of a clip for sharing, written to one Exports
//! folder and never shown in the library. This module holds what the user sets (the presets in
//! menu order, the folder, whether Explorer opens when the queue runs empty) and the edits the
//! Settings section makes to the list; [`plan()`] (module `plan`) turns a preset and a clip's facts
//! into what an export makes, and [`export_file_name`] (module `name`) names the file.
//!
//! A settings file without the section loads the shipped three ([`ExportPreset::shipped`]); a
//! preset this build cannot read is left out and the rest load. Every own number here (the
//! ranges, the cap of nine, the name's length) is ours.
//!
//! A running or waiting export carries the values it was asked with, not the preset's id, so an
//! edit here never changes it.

mod columns;
mod name;
mod plan;
mod recode;

use std::path::{Path, PathBuf};

use bsp_i18n::t;
use serde::{Deserialize, Deserializer, Serialize};

use crate::clip::VideoCodec;
use crate::units::{Bitrate, ByteSize};

pub use columns::{Columns, TRACK_BITRATE, Taken, clip_facts, columns};
pub use name::{export_file_name, file_safe};
pub use plan::{CONTAINER, ClipFacts, FIT_SHARE_PERCENT, LADDER, Plan, Step, TooLong, plan};
pub use recode::{Lowered, Recode, Template};

/// At most nine presets: the digits 1 to 9 pick them and the menu stays one short list (ours).
pub const MAX_PRESETS: usize = 9;

/// The longest name a preset keeps, in characters (ours): it ends every export's file name.
pub const MAX_NAME_CHARS: usize = 40;

/// The folder inside the clips folder exports go to while [`ExportSettings::folder`] is `None`.
pub const DEFAULT_FOLDER_NAME: &str = "Exports";

/// The smallest and largest file size a size preset may name (ours): 1 MB, and 10 GB, far above
/// any chat's limit.
pub const SIZE_RANGE: (ByteSize, ByteSize) =
    (ByteSize::from_bytes(1_000_000), ByteSize::from_bytes(10_000_000_000));

/// The lowest and highest bitrate a bitrate preset may name (ours): the ladder's last step and
/// the recording's own top.
pub const BITRATE_RANGE: (Bitrate, Bitrate) = (Bitrate::from_kbps(500), Bitrate::from_mbps(400));

/// The sound qualities a mixed track is offered at: AAC-LC rates the Media Foundation encoder
/// documents.
pub const SOUND_BITRATES: [Bitrate; 4] = [
    Bitrate::from_kbps(96),
    Bitrate::from_kbps(128),
    Bitrate::from_kbps(160),
    Bitrate::from_kbps(192),
];

/// The export section of the settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportSettings {
    /// The presets in menu order, nine at most; empty when the user deleted every one.
    #[serde(deserialize_with = "read_presets")]
    pub presets: Vec<ExportPreset>,
    /// Where exports go; `None` is `<clips folder>\Exports` ([`ExportSettings::exports_folder`]).
    pub folder: Option<PathBuf>,
    /// "Open the folder": Explorer opens on the Exports folder with the new files selected when
    /// the queue runs empty. On by default.
    pub reveal: bool,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self { presets: ExportPreset::shipped().to_vec(), folder: None, reveal: true }
    }
}

/// One preset: what the user picks in the Export menu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportPreset {
    /// Stable: the shipped ones keep theirs, so Reset knows what to restore.
    pub id: PresetId,
    /// The user's words; also the file name's suffix ([`export_file_name`]).
    pub name: String,
    pub limit: Limit,
    /// The most lines of the picture.
    pub picture: Picture,
    /// The most frames a second.
    pub frame_rate: RateCap,
    /// Only what the graphics card encodes; the export fails with its reason otherwise.
    pub codec: VideoCodec,
    pub sound: Sound,
    /// The mixed track's AAC bitrate, one of [`SOUND_BITRATES`]; separate tracks are copied as
    /// they are.
    pub sound_bitrate: Bitrate,
    /// The input overlay is burnt in when the clip shows it; `false` never.
    pub overlay: bool,
}

/// A preset's stable id: `discord`, `youtube`, `compact` for the shipped ones, `own-<n>` for the
/// user's.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PresetId(String);

impl PresetId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The one limit a preset keeps to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Limit {
    /// "Fits in": the whole file, decimal (1 MB = 1,000,000 bytes). The bitrate follows from the
    /// clip's length, the picture and frame rate by the ladder when they are "as it fits".
    Size(ByteSize),
    /// The video bitrate at the preset's largest picture and frame rate; a smaller result gets
    /// its share ([`plan()`]).
    Bitrate(Bitrate),
}

impl Limit {
    /// A size limit of `mb` decimal megabytes.
    pub const fn megabytes(mb: u64) -> Self {
        Self::Size(ByteSize::from_bytes(mb.saturating_mul(1_000_000)))
    }

    /// The limit clamped into [`SIZE_RANGE`] or [`BITRATE_RANGE`].
    #[must_use]
    pub fn normalized(self) -> Self {
        match self {
            Self::Size(size) => Self::Size(size.clamp(SIZE_RANGE.0, SIZE_RANGE.1)),
            Self::Bitrate(rate) => Self::Bitrate(rate.clamp(BITRATE_RANGE.0, BITRATE_RANGE.1)),
        }
    }
}

/// The picture: the most lines, the width following the clip's shape, never larger than the
/// clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Picture {
    /// Chosen by the ladder for the clip's length; size presets only (a bitrate preset reads it
    /// as [`Picture::Source`]).
    #[serde(rename = "as_it_fits")]
    AsItFits,
    #[serde(rename = "source")]
    Source,
    #[serde(rename = "1440p")]
    P1440,
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "480p")]
    P480,
}

/// The frame rate: at most this, never more than the clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RateCap {
    /// Chosen by the ladder for the clip's length; size presets only (a bitrate preset reads it
    /// as [`RateCap::Source`]).
    #[serde(rename = "as_it_fits")]
    AsItFits,
    #[serde(rename = "source")]
    Source,
    #[serde(rename = "60")]
    Fps60,
    #[serde(rename = "30")]
    Fps30,
}

/// The sound of an export.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    /// One stereo track of every kept track mixed: most players play only a file's first track.
    #[default]
    Mixed,
    /// Each kept track copied as it is.
    Separate,
}

impl Picture {
    pub const ALL: [Self; 6] =
        [Self::AsItFits, Self::Source, Self::P1440, Self::P1080, Self::P720, Self::P480];

    pub fn label(self) -> &'static str {
        match self {
            Self::AsItFits => t!("export.fits"),
            Self::Source => t!("export.source"),
            Self::P1440 => "1440p",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
            Self::P480 => "480p",
        }
    }

    /// The most lines; `None` for the clip's own (and for "as it fits", which the ladder sets).
    pub const fn lines(self) -> Option<u32> {
        match self {
            Self::AsItFits | Self::Source => None,
            Self::P1440 => Some(1440),
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
            Self::P480 => Some(480),
        }
    }
}

impl RateCap {
    pub const ALL: [Self; 4] = [Self::AsItFits, Self::Source, Self::Fps60, Self::Fps30];

    pub fn label(self) -> &'static str {
        match self {
            Self::AsItFits => t!("export.fits"),
            Self::Source => t!("export.source"),
            Self::Fps60 => "60",
            Self::Fps30 => "30",
        }
    }

    /// The most frames a second; `None` for the clip's own (and for "as it fits").
    pub const fn fps(self) -> Option<u32> {
        match self {
            Self::AsItFits | Self::Source => None,
            Self::Fps60 => Some(60),
            Self::Fps30 => Some(30),
        }
    }
}

impl Sound {
    pub const ALL: [Self; 2] = [Self::Mixed, Self::Separate];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mixed => t!("export.sound.mixed"),
            Self::Separate => t!("export.sound.separate"),
        }
    }
}

impl ExportPreset {
    /// The shipped three, in menu order. All H.264 with AAC.
    pub fn shipped() -> [Self; 3] {
        let preset = |id: &str, name: &str, limit, picture, frame_rate, sound_kbps| Self {
            id: PresetId::new(id),
            name: name.to_owned(),
            limit,
            picture,
            frame_rate,
            codec: VideoCodec::H264,
            sound: Sound::Mixed,
            sound_bitrate: Bitrate::from_kbps(sound_kbps),
            overlay: true,
        };
        [
            // Discord's free upload limit as of August 2026 [docs: its File Attachments FAQ].
            preset(
                "discord",
                "Discord",
                Limit::megabytes(20),
                Picture::AsItFits,
                RateCap::AsItFits,
                128,
            ),
            // YouTube's recommended rate for 1440p at 48 to 60 fps [docs: YouTube Help 1722171].
            preset(
                "youtube",
                "YouTube",
                Limit::Bitrate(Bitrate::from_mbps(24)),
                Picture::P1440,
                RateCap::Fps60,
                192,
            ),
            preset(
                "compact",
                "Compact",
                Limit::Bitrate(Bitrate::from_mbps(8)),
                Picture::P1080,
                RateCap::Fps60,
                160,
            ),
        ]
    }

    /// The shipped preset of this id, as it shipped.
    pub fn shipped_by_id(id: &PresetId) -> Option<Self> {
        Self::shipped().into_iter().find(|preset| preset.id == *id)
    }

    /// The name in the language in use: the file keeps the name a preset shipped with, so it
    /// reads the same in every language, and a name the user gave stays theirs.
    pub fn label(&self) -> &str {
        match (self.id.as_str(), self.name.as_str()) {
            ("compact", "Compact") => t!("export.preset.compact"),
            (_, name) => name,
        }
    }

    /// Whether this is a shipped preset the user changed: what Reset offers.
    pub fn resettable(&self) -> bool {
        Self::shipped_by_id(&self.id).is_some_and(|shipped| shipped != *self)
    }

    /// The sound this preset adds to a file of `tracks` kept tracks, each `track_bitrate` when
    /// copied: one mixed track at the preset's bitrate, or the tracks as they are.
    pub fn sound_cost(&self, tracks: u32, track_bitrate: Bitrate) -> Bitrate {
        match self.sound {
            Sound::Mixed if tracks == 0 => Bitrate::from_bps(0),
            Sound::Mixed => self.sound_bitrate,
            Sound::Separate => Bitrate::from_bps(track_bitrate.as_bps().saturating_mul(tracks)),
        }
    }

    /// The preset with every value in its range: the limit clamped, "as it fits" only under a
    /// size limit, the sound bitrate on the nearest offered one, the name at most
    /// [`MAX_NAME_CHARS`].
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.limit = self.limit.normalized();
        if matches!(self.limit, Limit::Bitrate(_)) {
            if self.picture == Picture::AsItFits {
                self.picture = Picture::Source;
            }
            if self.frame_rate == RateCap::AsItFits {
                self.frame_rate = RateCap::Source;
            }
        }
        let wanted = self.sound_bitrate.as_bps();
        self.sound_bitrate = SOUND_BITRATES
            .into_iter()
            .min_by_key(|rate| rate.as_bps().abs_diff(wanted))
            .unwrap_or(SOUND_BITRATES[1]);
        if let Some((cut, _)) = self.name.char_indices().nth(MAX_NAME_CHARS) {
            self.name.truncate(cut);
        }
        self
    }
}

impl ExportSettings {
    /// The folder exports go to, given the clips folder the library uses.
    pub fn exports_folder(&self, clips_folder: &Path) -> PathBuf {
        self.folder.clone().unwrap_or_else(|| clips_folder.join(DEFAULT_FOLDER_NAME))
    }

    /// Whether another preset fits under [`MAX_PRESETS`].
    pub fn can_add(&self) -> bool {
        self.presets.len() < MAX_PRESETS
    }

    /// "New preset": a copy of the shipped Compact named "New preset", at the end; its index, or
    /// `None` at the cap.
    pub fn add_new(&mut self) -> Option<usize> {
        let [.., compact] = ExportPreset::shipped();
        let preset = ExportPreset {
            id: self.fresh_id(),
            name: t!("export.preset.new").to_owned(),
            ..compact
        };
        self.insert(self.presets.len(), preset)
    }

    /// Duplicate: a copy of the preset at `at`, named `<name> copy`, right after it; its index,
    /// or `None` at the cap or for an index past the list.
    pub fn duplicate(&mut self, at: usize) -> Option<usize> {
        let source = self.presets.get(at)?;
        let mut copy = ExportPreset { id: self.fresh_id(), ..source.clone() };
        copy.name = t!("export.preset.copy", name = source.label());
        self.insert(at + 1, copy.normalized())
    }

    /// Moves the preset at `from` to `to` (both held to the list); the menu takes the new order.
    pub fn move_preset(&mut self, from: usize, to: usize) {
        if from >= self.presets.len() {
            return;
        }
        let preset = self.presets.remove(from);
        let to = to.min(self.presets.len());
        self.presets.insert(to, preset);
    }

    /// Reset: the shipped preset at `at` back to its shipped values; `false` when it is no
    /// shipped one.
    pub fn reset(&mut self, at: usize) -> bool {
        let Some(preset) = self.presets.get_mut(at) else { return false };
        let Some(shipped) = ExportPreset::shipped_by_id(&preset.id) else { return false };
        *preset = shipped;
        true
    }

    /// Delete: removes the preset at `at` and hands it back with its index for the Undo toast.
    pub fn delete(&mut self, at: usize) -> Option<(usize, ExportPreset)> {
        (at < self.presets.len()).then(|| (at, self.presets.remove(at)))
    }

    /// Undo of a delete: puts `preset` back at `at` (held to the list); `None` at the cap or when
    /// a preset of its id came back in the meantime.
    pub fn undo_delete(&mut self, at: usize, preset: ExportPreset) -> Option<usize> {
        if self.presets.iter().any(|kept| kept.id == preset.id) {
            return None;
        }
        self.insert(at.min(self.presets.len()), preset)
    }

    /// "Restore the shipped ones": every shipped preset the list lacks comes back at the end, in
    /// shipped order, as far as the cap lets; the shipped ones still listed keep the user's
    /// values (Reset restores those one by one). The number added.
    pub fn restore_shipped(&mut self) -> usize {
        let mut added = 0;
        for shipped in ExportPreset::shipped() {
            let listed = self.presets.iter().any(|preset| preset.id == shipped.id);
            if !listed && self.insert(self.presets.len(), shipped).is_some() {
                added += 1;
            }
        }
        added
    }

    /// The section with every value in its range: each preset normalized, a repeated id given a
    /// fresh one, the list cut to [`MAX_PRESETS`].
    #[must_use]
    pub fn normalized(mut self) -> Self {
        let read = std::mem::take(&mut self.presets);
        for preset in read.into_iter().take(MAX_PRESETS) {
            let mut preset = preset.normalized();
            if self.presets.iter().any(|kept| kept.id == preset.id) {
                preset.id = self.fresh_id();
            }
            self.presets.push(preset);
        }
        self
    }

    /// Inserts `preset` at `at` unless the list is at the cap.
    fn insert(&mut self, at: usize, preset: ExportPreset) -> Option<usize> {
        self.can_add().then(|| {
            self.presets.insert(at, preset);
            at
        })
    }

    /// The lowest `own-<n>` no preset of the list holds.
    fn fresh_id(&self) -> PresetId {
        (1..=MAX_PRESETS + 1)
            .map(|n| PresetId(format!("own-{n}")))
            .find(|id| self.presets.iter().all(|preset| preset.id != *id))
            .unwrap_or_else(|| PresetId::new("own"))
    }
}

/// Reads the list of presets, leaving out each one this build cannot read (an unknown codec
/// from a newer build, a hand-edited value), so the rest load (rule `desktop`: a corrupt file
/// must not stop the app).
fn read_presets<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<ExportPreset>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Lenient {
        Known(ExportPreset),
        Other(serde::de::IgnoredAny),
    }
    let read = Option::<Vec<Lenient>>::deserialize(deserializer)?.unwrap_or_default();
    let known = read.into_iter().filter_map(|item| match item {
        Lenient::Known(preset) => Some(preset),
        Lenient::Other(_) => None,
    });
    Ok(known.collect())
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
