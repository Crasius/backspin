//! Slots: the small spots the app draws anyway and fills with an add-on's data. An add-on pushes
//! [`super::FromAddon::Slots`] while the app watches ([`super::ToAddon::Watch`]); the app's frame
//! reads the last state from memory.
//!
//! A slot says what is **live** about a clip: in flight, waiting, failed. Where a clip is
//! needs no message; it is in the clip's sidecar. An add-on that wants more than text in such
//! a spot draws a view.
//!
//! **Phases.** An upload's slot names its [`Phase`], so the app draws every add-on's upload
//! the same way: queued, going (with its [`Progress`] and its rate), waiting (the slot's line
//! says why), failed (the line says why; the app offers "Try again", which is the add-on's
//! [`super::action::UPLOAD_NOW`] again) and done (uploaded while the add-on runs: the app shows
//! a short "Uploaded" and then only the quiet mark of the clip's place). A slot without a phase
//! is a plain line about the clip, which the app shows where the user asks for details and on
//! the card only in a warning or bad tone.
//!
//! **Started at once.** The app shows a clip queued from the moment the user picks
//! [`super::action::UPLOAD_NOW`] until the add-on's next `Slots`, so an add-on that queues the
//! clip pushes its slots with the clip in them after its `Done`.
//!
//! **Links** ([`Links`]) are what lasts: which clips have a public link, and whether the add-on
//! makes new ones. Pushed as the slots are, so a card carries its mark and a menu knows its
//! entries before the add-on answered for the clip.
//!
//! **A job in steps** ([`Step`]): a job that does one thing after the other names the one it is at,
//! and its progress counts that step alone.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Clips one [`super::FromAddon::Slots`] names at most (our own bound: the message crosses
/// whole).
pub const MAX_SLOTS: usize = 2048;

/// Clips one [`super::FromAddon::Links`] names at most (our own bound, as [`MAX_SLOTS`]).
pub const MAX_LINKS: usize = 8192;

/// The public links to the user's clips (module doc, Links).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Links {
    /// The add-on makes links now: the user's plan has them.
    pub can_share: bool,
    pub clips: Vec<ClipLink>,
}

/// A clip with a public link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipLink {
    /// The clip's id as text.
    pub clip: String,
    /// The service blocked it: it plays for nobody.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blocked: bool,
}

/// What a job does now, and which of its steps that is (module doc, A job in steps).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub does: Doing,
    /// From 1.
    pub at: u8,
    pub of: u8,
}

/// The kinds of a [`Step`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Doing {
    /// The clip comes from its copy.
    Downloading,
    /// A file with the same picture is written.
    Preparing,
    /// The picture is encoded again.
    Encoding,
    Uploading,
    /// The link itself is made.
    Linking,
}

/// What an add-on has to say about one clip now.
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
    /// Bytes a second while the upload goes, as the add-on measured them lately.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<u64>,
    /// A small picture with a few words on the card, for a plain line in a calm tone; an upload
    /// or a warning takes its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portrait: Option<Portrait>,
    /// What the clip belongs to with others (a match): the wall may stand them together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Group>,
    /// Who killed whom in the clip: the Viewer shows it over the clip's moments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed: Option<Arc<Feed>>,
}

/// The kills behind a clip's markers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feed {
    /// Everyone in it once: the picture (which need not be there) and the name.
    pub people: Vec<Portrait>,
    /// In time order. The numbers in it are places in [`Self::people`].
    pub kills: Vec<FeedKill>,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde hands a reference")]
fn is_none(run: &u8) -> bool {
    *run == 0
}

/// The kill one marker of the clip stands for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedKill {
    /// The marker's kind and its time in the clip, in 100 ns units as the sidecar has it. The
    /// kind is empty for a kill the clip does not show: it stands before the one that went on
    /// with its run.
    pub marker: String,
    pub at: i64,
    /// Its number in the run of the user's kills it is of, as the game counts them; 0 for a kill
    /// that is not the user's.
    #[serde(default, skip_serializing_if = "is_none")]
    pub run: u8,
    /// `None` when no player did it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub killer: Option<u8>,
    pub victim: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assists: Vec<u8>,
}

/// Clips that belong together, as the heading over them says it. Every clip of the group carries
/// the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// The add-on's own name for the group.
    pub id: String,
    /// When it began, in milliseconds since the Unix epoch: its place on the wall.
    pub at: i64,
    /// "Kha'Zix 8/3/12".
    pub title: String,
    /// How it ended ("Victory").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<SlotLine>,
    /// "ARAM: Mayhem, 18 min".
    pub details: String,
    /// Small pictures after the details in sets (the items of a match), each with its name for the
    /// tooltip. A message holds only so much, so one clip of the group may carry them for all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<Vec<Portrait>>,
}

/// Matches one [`super::FromAddon::Matches`] names at most (our own bound, as [`MAX_SLOTS`]).
pub const MAX_MATCHES: usize = 2048;

/// A match the user played, whether a clip of it is here or not: a row of the match history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Match {
    /// As the slots of its clips name it; its small pictures are the items alone, and none where
    /// the message has no room left.
    pub group: Group,
    /// The game's name.
    pub game: String,
    /// "8/3/12", the end of the group's title; empty while it is not known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub score: String,
    /// A PNG of the add-on's own on this PC that stands for what was played.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PathBuf>,
    /// The game's logo as a PNG of the add-on's own; one match of a game carries it for all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<PathBuf>,
}

/// A picture that stands for what a clip shows (who was played), and a few words beside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Portrait {
    /// A PNG of the add-on's own on this PC.
    pub file: PathBuf,
    pub words: String,
}

impl ClipSlot {
    /// A slot of `clip` in `phase` with the line `text`, nothing else.
    pub fn upload(clip: String, phase: Phase, text: String, tone: Tone) -> Self {
        let line = Some(SlotLine { text, tone });
        Self {
            clip,
            badge: None,
            line,
            progress: None,
            phase: Some(phase),
            rate: None,
            portrait: None,
            group: None,
            feed: None,
        }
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
    /// It went up while the add-on runs.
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
    fn an_older_add_ons_slot_reads_and_progress_never_leaves_its_bar() {
        let read: ClipSlot =
            serde_json::from_str(r#"{"clip":"07","line":{"text":"Waiting for the game"}}"#)
                .unwrap();
        assert_eq!(read.line.unwrap().tone, Tone::Neutral);
        assert_eq!((read.phase, read.rate), (None, None), "a slot of an older add-on reads");
        assert!((Progress { done: 1, total: 4 }.fraction() - 0.25).abs() < f32::EPSILON);
        assert!((Progress { done: 9, total: 4 }.fraction() - 1.0).abs() < f32::EPSILON);
        assert!(Progress { done: 9, total: 0 }.fraction().abs() < f32::EPSILON);
    }
}
