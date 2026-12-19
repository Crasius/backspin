//! What a change of the recording and audio settings does to the game that runs: the one answer
//! the recorder's pipeline acts on and the settings page shows next to a changed row.
//!
//! Both compare the effective settings of one game before and after ([`Settings::for_game`]), so
//! a change to the all-games values a game does not follow, or to another game's own values, is
//! no change for it.
//!
//! | Class | Fields | Why |
//! |---|---|---|
//! | [`ChangeClass::NextUse`] | the clip lengths, the buffer's start with the game, the microphone's device while its track is off, the press depth | Nothing that runs was built from them: a clip length is read when a clip is saved, the start with the game when a game is seen, the depth switch when a session starts. |
//! | [`ChangeClass::Live`] | the bitrate or quality level and the switch between them, the replay buffer's length, the mouse cursor, the sharper regions, recording input and its capture set | The encoder takes a new rate control in its session and a new region map with its next frame, the ring a new span and byte budget with its packets kept, the capture a new cursor switch, the recorder's window thread a new input gate with its next status refresh. |
//! | [`ChangeClass::Restart`] | the frame rate, the resolution, the codec, HDR, 4:4:4, the capture source, where the buffer is kept, the audio tracks, the microphone's device while its track is on, the audio bitrate, the GPU | A file holds one video format and one set of audio tracks, and the device, the encoder, the capture and the ring's storage are what the session was built on (the GPU's vendor decides the encoder). |
//!
//! One live change can still restart the pipeline: a bitrate above what the AV1 level of the
//! running stream allows. The encoder picks that level when the session starts, from the size,
//! the frame rate and the bitrate of that moment, and a stream keeps its level; the recorder
//! then restarts the pipeline as for a restart change (`bsp_engine`'s `control::settings`). The
//! model does not know the level, so the class of every rate control change is `Live`: a lower
//! bitrate, one within the level and a quality level always are.
//!
//! 4:4:4 is a restart for more than the file: the conversion writes another texture
//! format, the encoder opens another profile, and NVENC changes neither the chroma format nor
//! the bit depth in a session (`bsp_encode`'s setup, Rate control in the session). The player's
//! answer the offer rests on (`Settings::playback`) is no field of a game and no change for a
//! running one: a session reads it when it starts.
//!
//! [`Settings::for_game`]: super::Settings::for_game

use super::{GameField, Settings};

/// What the pipeline of a running game does with a change (module doc). Ordered by weight, so the
/// class of several changes is their largest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChangeClass {
    /// Nothing that runs changes; the value is read when it is next needed.
    NextUse,
    /// Applied to the running pipeline at once: the replay buffer keeps what it holds and a
    /// running recording goes on in its file.
    Live,
    /// The pipeline restarts at the change: the replay buffer starts over, and a running
    /// recording ends and goes on in a new file.
    Restart,
}

impl ChangeClass {
    /// The words next to a changed row while its game runs.
    pub const fn label(self) -> &'static str {
        match self {
            Self::NextUse => "Applies from the next use",
            Self::Live => "Applies now",
            Self::Restart => "Restarts the replay buffer",
        }
    }
}

impl GameField {
    /// What the running pipeline does when the game's effective settings go from `old` to `new`
    /// in this field; `None` when the field's value stays (module doc).
    pub fn change(self, old: &Settings, new: &Settings) -> Option<ChangeClass> {
        if !self.differs(old, new) {
            return None;
        }
        Some(match self {
            Self::ClipLength | Self::ShortClipLength | Self::BufferWithGame | Self::InputDepth => {
                ChangeClass::NextUse
            }
            Self::RateControl
            | Self::ReplayBuffer
            | Self::Cursor
            | Self::SharpRegions
            | Self::Input
            | Self::InputKeys => ChangeClass::Live,
            // A device nothing records from: its track is off before and after.
            Self::MicrophoneDevice if !old.audio.microphone && !new.audio.microphone => {
                ChangeClass::NextUse
            }
            Self::Codec
            | Self::FrameRate
            | Self::Resolution
            | Self::BufferStorage
            | Self::Hdr
            | Self::FullChroma
            | Self::Capture
            | Self::SystemAudio
            | Self::Microphone
            | Self::MicrophoneDevice
            | Self::AudioBitrate => ChangeClass::Restart,
        })
    }
}

/// What the running pipeline does when the game's effective settings go from `old` to `new`: the
/// largest class of the recording and audio fields that changed, and [`ChangeClass::Restart`]
/// for another GPU. `None` when none of them changed, whatever else did.
pub fn change_class(old: &Settings, new: &Settings) -> Option<ChangeClass> {
    let gpu = (old.general.gpu_luid != new.general.gpu_luid).then_some(ChangeClass::Restart);
    GameField::ALL.iter().filter_map(|field| field.change(old, new)).chain(gpu).max()
}

#[cfg(test)]
#[path = "change_tests.rs"]
mod tests;
