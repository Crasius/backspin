//! Recording and audio settings per game: each game the user keeps in the list has an entry of
//! its own values over the all-games ones.
//!
//! - **Field by field.** An entry ([`GameOverrides`]) holds an `Option` per field of
//!   [`RecordingSettings`] and [`AudioSettings`]. `None` follows the all-games value, also when
//!   that changes later; `Some` is the game's own value and stays, even while it equals the
//!   all-games one. [`GameField`] names the fields, so the settings page marks, sets and resets a
//!   row without knowing its type.
//! - **An entry is the user's.** A game has an entry from the moment the user adds it
//!   ([`PerGameSettings::add`]) until they remove it ([`PerGameSettings::remove`]), with or
//!   without an own value: an entry without one is how "added, nothing set yet" is stored, so
//!   [`Settings::normalized`] never drops it.
//! - **The effective settings.** [`Settings::for_game`] is the settings a game runs on: its own
//!   values over the all-games ones, clamped like every setting. The recorder's pipeline runs a
//!   session on exactly these; what a change of them does to a running session is
//!   [`GameField::change`] (module `change`).
//! - **Ranges.** [`Settings::normalized`] clamps each own value into its range and against the
//!   game's effective values: a game's clip length stays within the replay buffer the game runs
//!   with, its own or the all-games one. A value the game follows is clamped where it is read
//!   ([`Settings::for_game`]), so a game with a short buffer of its own gets a clip length within
//!   it without owning one.
//! - **In the file.** The section `per_game` maps a game's id to its own values and writes only
//!   those: `{"cs2": {"recording": {"frame_rate": 240}}}`. A file without the section has no
//!   entry. The microphone's device is the one field whose own value can be "none" (the default
//!   device), stored as `null`; a missing key follows.
//!
//! [`Settings::normalized`]: super::Settings::normalized
//! [`Settings::for_game`]: super::Settings::for_game

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

use super::{
    AudioSettings, BufferStorage, CaptureSource, OutputResolution, RateControl, RecordingSettings,
    Settings, SharpRegions,
};
use crate::clip::VideoCodec;
use crate::clip::overlay::KeySet;
use crate::game::GameId;
use crate::time::TimeSpan;
use crate::units::Bitrate;

/// A game's own recording values; `None` follows the all-games value (module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codec: Option<VideoCodec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<OutputResolution>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_control: Option<RateControl>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replay_buffer: Option<TimeSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buffer_with_game: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buffer_storage: Option<BufferStorage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip_length: Option<TimeSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short_clip_length: Option<TimeSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hdr: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_chroma: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture: Option<CaptureSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<bool>,
    /// `Some` of no region is the game's own choice of none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sharp_regions: Option<SharpRegions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<bool>,
    /// `Some` of no key is the game's own choice to record the mouse alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_keys: Option<KeySet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_depth: Option<bool>,
}

/// A game's own audio values; `None` follows the all-games value (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub microphone: Option<bool>,
    /// `Some(None)` is the game's own choice of the default device (module doc, In the file).
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "own_value")]
    #[expect(
        clippy::option_option,
        reason = "the outer one is every field's own-or-follows; the inner one is the setting itself"
    )]
    pub microphone_device: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<Bitrate>,
}

/// A key that is there is the game's own value, `null` included; serde alone reads `null` as
/// "follows".
fn own_value<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// One game's entry: its own recording and audio values (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameOverrides {
    #[serde(skip_serializing_if = "is_default")]
    pub recording: RecordingOverrides,
    #[serde(skip_serializing_if = "is_default")]
    pub audio: AudioOverrides,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// A game's own values of one section, written over that section's settings.
trait OwnValues<S> {
    fn write_over(&self, settings: &mut S);
}

/// The field table: per section of the settings, each [`GameField`] with the field it stands
/// for, which has the same name in the settings and in the overrides. Everything that works
/// field by field is made from it, so no field is missing from one of them.
macro_rules! game_fields {
    ($($section:ident: $settings:ty {
        $($(#[$doc:meta])* $variant:ident => $field:ident,)*
    })*) => {
        /// A recording or audio setting a game can have its own value of (module doc).
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum GameField {
            $($($(#[$doc])* $variant,)*)*
        }

        impl GameField {
            /// Every field, the recording ones first, in the order of the settings.
            pub const ALL: &'static [Self] = &[$($(Self::$variant,)*)*];

            /// Whether the field's value differs between `old` and `new`.
            pub fn differs(self, old: &Settings, new: &Settings) -> bool {
                match self {
                    $($(Self::$variant => old.$section.$field != new.$section.$field,)*)*
                }
            }
        }

        impl GameOverrides {
            /// Whether the game has its own value of `field`.
            pub fn is_overridden(&self, field: GameField) -> bool {
                match field {
                    $($(GameField::$variant => self.$section.$field.is_some(),)*)*
                }
            }

            /// `field` follows the all-games value again.
            pub fn reset(&mut self, field: GameField) {
                match field {
                    $($(GameField::$variant => self.$section.$field = None,)*)*
                }
            }

            /// Makes the value `recording` or `audio` holds for `field` the game's own.
            fn take(&mut self, field: GameField, recording: &RecordingSettings, audio: &AudioSettings) {
                let from = Sections { recording, audio };
                match field {
                    $($(GameField::$variant => {
                        self.$section.$field = Some(Clone::clone(&from.$section.$field));
                    })*)*
                }
            }
        }

        $(impl OwnValues<$settings> for GameOverrides {
            fn write_over(&self, settings: &mut $settings) {
                $(if let Some(own) = &self.$section.$field {
                    settings.$field = Clone::clone(own);
                })*
            }
        })*
    };
}

/// The two sections the field table reads a value from.
struct Sections<'a> {
    recording: &'a RecordingSettings,
    audio: &'a AudioSettings,
}

game_fields! {
    recording: RecordingSettings {
        Codec => codec,
        FrameRate => frame_rate,
        Resolution => resolution,
        /// The bitrate or the constant-quality level.
        RateControl => rate_control,
        /// The replay buffer's length.
        ReplayBuffer => replay_buffer,
        BufferWithGame => buffer_with_game,
        BufferStorage => buffer_storage,
        ClipLength => clip_length,
        ShortClipLength => short_clip_length,
        Hdr => hdr,
        /// 4:4:4.
        FullChroma => full_chroma,
        Capture => capture,
        Cursor => cursor,
        /// The parts of the picture that get more of the bitrate.
        SharpRegions => sharp_regions,
        /// Record the mouse and the keys beside the video.
        Input => input,
        /// The capture set: the keys whose presses are stored.
        InputKeys => input_keys,
        /// Record the press depth of those keys on a keyboard with analog keys.
        InputDepth => input_depth,
    }
    audio: AudioSettings {
        /// The track of everything else the PC plays.
        SystemAudio => system,
        /// The microphone's track.
        Microphone => microphone,
        MicrophoneDevice => microphone_device,
        AudioBitrate => bitrate,
    }
}

impl GameOverrides {
    /// Whether the game follows the all-games value of every field.
    pub fn is_empty(&self) -> bool {
        is_default(self)
    }

    /// Makes the value `from` holds for `field` the game's own. `from` is any settings with the
    /// wanted value in it: the page edits a copy of the game's effective settings and hands it
    /// over.
    pub fn set(&mut self, field: GameField, from: &Settings) {
        self.take(field, &from.recording, &from.audio);
    }

    /// The all-games recording settings with the game's own values over them, clamped.
    fn recording(&self, all_games: &RecordingSettings) -> RecordingSettings {
        let mut own = *all_games;
        self.write_over(&mut own);
        own.normalized()
    }

    /// The all-games audio settings with the game's own values over them, clamped.
    fn audio(&self, all_games: &AudioSettings) -> AudioSettings {
        let mut own = all_games.clone();
        self.write_over(&mut own);
        own.normalized()
    }

    /// Clamps every own value into its range and against the values the game runs on (module
    /// doc, Ranges).
    fn normalize(&mut self, recording: &RecordingSettings, audio: &AudioSettings) {
        let (recording, audio) = (self.recording(recording), self.audio(audio));
        for &field in GameField::ALL {
            if self.is_overridden(field) {
                self.take(field, &recording, &audio);
            }
        }
    }
}

/// The games with an entry and their own values (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PerGameSettings {
    games: BTreeMap<GameId, GameOverrides>,
}

impl PerGameSettings {
    /// The games with an entry, by id.
    pub fn games(&self) -> impl Iterator<Item = &GameId> {
        self.games.keys()
    }

    pub fn contains(&self, game: &GameId) -> bool {
        self.games.contains_key(game)
    }

    /// The game's own values; `None` without an entry.
    pub fn get(&self, game: &GameId) -> Option<&GameOverrides> {
        self.games.get(game)
    }

    /// Adds `game` to the list, with no own value yet; an entry that is there stays as it is.
    /// The entry comes back for the page to edit.
    pub fn add(&mut self, game: &GameId) -> &mut GameOverrides {
        self.games.entry(game.clone()).or_default()
    }

    /// Takes `game` off the list with all its own values; `false` when it had no entry.
    pub fn remove(&mut self, game: &GameId) -> bool {
        self.games.remove(game).is_some()
    }

    /// Whether `game` has its own value of `field`.
    pub fn is_overridden(&self, game: &GameId, field: GameField) -> bool {
        self.get(game).is_some_and(|own| own.is_overridden(field))
    }

    /// Makes the value `from` holds for `field` the own value of `game`
    /// ([`GameOverrides::set`]); a game without an entry gets one.
    pub fn set(&mut self, game: &GameId, field: GameField, from: &Settings) {
        self.add(game).set(field, from);
    }

    /// `field` of `game` follows the all-games value again; the game's entry stays.
    pub fn reset(&mut self, game: &GameId, field: GameField) {
        if let Some(own) = self.games.get_mut(game) {
            own.reset(field);
        }
    }

    /// The recording settings `game` runs on (module doc, The effective settings).
    pub(super) fn recording(
        &self,
        game: &GameId,
        all_games: &RecordingSettings,
    ) -> RecordingSettings {
        self.get(game).map_or_else(|| all_games.normalized(), |own| own.recording(all_games))
    }

    /// The audio settings `game` runs on (module doc, The effective settings).
    pub(super) fn audio(&self, game: &GameId, all_games: &AudioSettings) -> AudioSettings {
        self.get(game).map_or_else(|| all_games.clone().normalized(), |own| own.audio(all_games))
    }

    /// Every entry with its own values clamped (module doc, Ranges); `recording` and `audio` are
    /// the all-games values, already clamped.
    pub(super) fn normalized(
        mut self,
        recording: &RecordingSettings,
        audio: &AudioSettings,
    ) -> Self {
        for own in self.games.values_mut() {
            own.normalize(recording, audio);
        }
        self
    }
}

#[cfg(test)]
#[path = "per_game_tests.rs"]
mod tests;
