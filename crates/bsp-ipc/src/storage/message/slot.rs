//! Slots: the small spots the app draws anyway and fills with a storage's data. A storage pushes
//! [`super::FromStorage::Slots`] while the app watches ([`super::ToStorage::Watch`]); the app's frame
//! reads the last state from memory.
//!
//! A slot says what is **live** about a clip: in flight, waiting, failed. Where a clip is
//! needs no message; it is in the clip's sidecar.
//!
//! **Phases.** An upload's slot names its [`Phase`], so the app draws every storage's upload
//! the same way: queued, going (with its [`Progress`] and its rate), waiting (the slot's line
//! says why), failed (the line says why; the app offers "Try again", which is
//! [`super::action::UPLOAD_NOW`] again) and done (uploaded while the storage runs: the app shows
//! a short "Uploaded" and then only the quiet mark of the clip's place). A slot without a phase
//! is a plain line about the clip, which the app shows where the user asks for details and on
//! the card only in a warning or bad tone.
//!
//! **Started at once.** The app shows a clip queued from the moment the user picks
//! [`super::action::UPLOAD_NOW`] until the storage's next `Slots`, so a storage that queues the
//! clip pushes its slots with the clip in them after its `Done`.

use serde::{Deserialize, Serialize};

/// Clips one [`super::FromStorage::Slots`] names at most (our own bound: the message crosses
/// whole).
pub const MAX_SLOTS: usize = 2048;

/// What a storage has to say about one clip now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipSlot {
    /// The clip's id as text.
    pub clip: String,
    /// A word on the card's badge ("Uploading").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    /// A line of text under the card's place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<SlotLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    /// Where the clip's upload stands (module doc, Phases); `None` for a plain line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<Phase>,
    /// Bytes a second while the upload goes, as the storage measured them lately.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<u64>,
}

impl ClipSlot {
    /// A slot of `clip` in `phase` with the line `text`, nothing else.
    pub fn upload(clip: String, phase: Phase, text: String, tone: Tone) -> Self {
        let line = Some(SlotLine { text, tone });
        Self { clip, badge: None, line, progress: None, phase: Some(phase), rate: None }
    }
}

/// Where a clip's upload stands (module doc, Phases).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Asked for; it goes when the clips before it went.
    Queued,
    /// Going up now.
    Going,
    /// Asked for, but something holds every upload back (the line says what).
    Waiting,
    /// It did not go up (the line says why); it waits for the user's "Try again".
    Failed,
    /// It went up while the storage runs.
    Done,
}

/// A line of text with the tone the app colours it in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotLine {
    pub text: String,
    #[serde(default)]
    pub tone: Tone,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    #[default]
    Neutral,
    Good,
    Warning,
    Bad,
}

/// How far something is: `done` of `total`, in the unit its sender counts in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

impl Progress {
    /// The part done, 0 to 1; 0 while the total is unknown.
    pub fn fraction(self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        #[expect(clippy::cast_precision_loss, reason = "a bar's length, not a byte count")]
        let part = self.done.min(self.total) as f32 / self.total as f32;
        part
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_never_leaves_its_bar() {
        assert!((Progress { done: 1, total: 4 }.fraction() - 0.25).abs() < f32::EPSILON);
        assert!((Progress { done: 9, total: 4 }.fraction() - 1.0).abs() < f32::EPSILON);
        assert!(Progress { done: 9, total: 0 }.fraction().abs() < f32::EPSILON);
    }
}
