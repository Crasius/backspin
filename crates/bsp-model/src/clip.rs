//! Clips and recordings as the library sees them: the sidecar JSON next to every video file
//! (rule `desktop`, Clip library). The library's catalogue is a cache of the sidecars' own words, so
//! the sidecar is the only durable record of a clip's game, events, trim and the user's labels, and
//! a new field is in the catalogue as soon as it is in a file.
//!
//! Schema changes add fields with serde defaults; [`SIDECAR_VERSION`] rises only when an old
//! reader would misread a new file. Fixtures of every version load in `bsp-store`'s tests.
//! Version 2 added the user's [`tags`]: a reader of version 1 drops them when it rewrites the
//! file.
//!
//! The [`facets`] of a clip's session came later without a new version: a file without them
//! loads as a clip with none, and a clip with none is written as before.
//!
//! Version 3 added the clip's copies on its cloud targets (as `cloud`): a file without
//! them loads as a clip never uploaded, and a clip without copies is written as before. A reader
//! of an older version drops them when it rewrites the file.
//!
//! Version 4 added the clip's input [`overlay`]: a reader of version 3 drops it when it
//! rewrites the file.
//!
//! Version 5 made the copies generic ([`Sidecar::copies`]): one shape for every add-on,
//! under `copies`. The `cloud` entries of version 3 and 4 still read, as copies of the add-on
//! `cloud-s3` ([`copy`], Copies of version 3 and 4), and are never written again. A reader of
//! version 4 finds no `cloud` and drops `copies` when it rewrites the file.
//!
//! [`Sidecar::brought_back`] came later without a new version: a file without it loads
//! as a clip never brought back, and such a clip is written as before. A reader of an older
//! build drops it when it rewrites the file; the clip is then under retention and the
//! automatic upload again, as every clip was before the field.
//!
//! Version 6 made the markers describe themselves: a marker names its kind by id
//! ([`marker`]) and the file holds, once per kind, its words, its mark and what it counts as
//! ([`Sidecar::kinds`], [`kinds`]). A file of an older version reads through the legacy table
//! (`legacy`), which fills the kinds in memory, so every later write stores them. A reader of
//! version 5 cannot read a marker of version 6; the base and its add-ons ship together.
//!
//! Version 7 added the collections the user put the clip in ([`Sidecar::collections`]): a file
//! without them loads as a clip in no collection, and a clip in none is written as before. A reader
//! of version 6 drops them when it rewrites the file.
//!
//! Version 8 added what add-ons know about the clip ([`Sidecar::ext`]): a file without it loads as
//! a clip no add-on knows anything about, and such a clip is written as before. A reader of
//! version 7 drops it when it rewrites the file.
//!
//! A long recording's [`course`] (its `rounds` and `matches`) came later without a new
//! version: a file without them loads as a recording whose game reported none, and a clip
//! without them is written as before.
//!
//! When the clip's first picture was taken ([`Sidecar::began`]) came later without a new version
//! too: a file without it loads as a clip nobody knows it of, and stays one. A reader of 0.7.3
//! drops it when it rewrites the file, so what it cuts from the clip's start leaves no wrong time.
//!
//! The pictures and videos in the clip's own look ([`Sidecar::films`]) came later without a new
//! version as well: a file without them loads as a clip with none, and such a clip is written as before.
//! A reader of 0.7.3 drops them when it rewrites the file, and their files stay beside the clip.
//!
//! [`Sidecar::interrupted`] came later without a new version as well: a file without it loads as a
//! clip that stands for itself. A reader of an older build drops it when it rewrites the file, and
//! the clip is then one like any other.
//!
//! - [`marker`]: an event inside a clip and the shapes it is stored in.
//! - [`kinds`]: the kinds of a clip's markers as its file describes them.
//! - [`tally`]: what a clip's markers count, for titles and the day's ranking.
//! - [`title`]: the title a clip's events give it.
//! - [`words`]: the kept English words of kinds and modes, said in the language in use.
//! - `legacy`: the kinds and the marker shapes of the versions before 6.
//! - [`copy`]: a clip's copies on the targets of add-ons, and where a clip is.
//! - [`course`]: the round states and matches a long recording's game reported while it ran.
//! - [`facets`]: the facts of a clip's game session the library filters by.
//! - [`overlay`]: the input overlay's switch, places and looks; the movement and the keys are in
//!   the companion file `<stem>.bspinput` (`bsp-input`). The pictures and videos over the clip
//!   ([`overlay::films`]), each one's file beside it.
//! - [`tags`]: the one spelling of a tag, and a clip's tag list.
//! - [`preview`]: the pieces the library's hover preview plays.

pub mod copy;
pub mod course;
pub mod facets;
pub mod kinds;
mod legacy;
pub mod marker;
pub mod overlay;
pub mod preview;
pub mod tags;
pub mod tally;
#[cfg(test)]
pub(crate) mod test_markers;
pub mod title;
pub mod words;

use std::collections::BTreeMap;
use std::path::Path;

use bsp_i18n::{Text, t, text};
use serde::{Deserialize, Serialize};

pub use copy::{ClipCopy, ClipPlace};
pub use course::{MatchMark, RoundMark};
pub use facets::{Facet, FacetKind};
pub use kinds::MarkerKind;
pub use marker::ClipMarker;
pub use overlay::{Films, InputOverlay};
pub use title::event_title;

use crate::addon::AddonId;
use crate::collection::CollectionId;
use crate::event::{Event, EventDef};
use crate::game::GameId;
use crate::ids::ClipId;
use crate::time::{TimeSpan, WallTime};
use crate::units::{Bitrate, FrameRate};

pub const SIDECAR_VERSION: u32 = 8;

/// How a clip came to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipKind {
    /// Saved by the user's hotkey.
    Manual,
    /// Saved by the trigger policy from game events.
    Auto,
    /// A long recording.
    Recording,
    /// Exported from the editor.
    Export,
}

impl ClipKind {
    /// The word on cards.
    pub fn label(self) -> &'static str {
        self.text().get()
    }

    /// That word by its name; a file name and a log line have it in English.
    pub const fn text(self) -> Text {
        match self {
            Self::Manual => text!("clip.manual"),
            Self::Auto => text!("clip.auto"),
            Self::Recording => text!("clip.recording"),
            Self::Export => text!("clip.export"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    #[default]
    Av1,
    Hevc,
    H264,
}

impl VideoCodec {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Av1 => "AV1",
            Self::Hevc => "HEVC",
            Self::H264 => "H.264",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoInfo {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    pub bitrate: Bitrate,
    /// 10-bit PQ (P010) instead of 8-bit BT.709.
    #[serde(default)]
    pub hdr: bool,
}

/// Which sound a track holds (product: Audio). The aliases are the words a recorder up to 0.7.3
/// names one in ([`crate::stats::HealthIssue::AudioDeviceLost`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioTrackKind {
    /// The game's process tree (WASAPI process loopback).
    #[serde(alias = "Game")]
    Game,
    /// Everything else the PC plays: voice chat, music, system sounds.
    #[serde(alias = "Other apps")]
    System,
    #[serde(alias = "Microphone")]
    Microphone,
}

impl AudioTrackKind {
    pub const ALL: [Self; 3] = [Self::Game, Self::System, Self::Microphone];

    pub fn label(self) -> &'static str {
        self.text().get()
    }

    /// The label by its name; a log line has it in English.
    pub const fn text(self) -> Text {
        match self {
            Self::Game => text!("track.game"),
            Self::System => text!("track.system"),
            Self::Microphone => text!("track.microphone"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioTrackInfo {
    pub kind: AudioTrackKind,
    pub sample_rate: u32,
    pub channels: u8,
}

/// In and out points, as offsets from the clip's first frame: each names a frame by its
/// presentation time, the out frame included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trim {
    pub start: TimeSpan,
    pub end: TimeSpan,
}

/// The user's verdict on a detector event, kept locally as a label (DT-10). A file of a version
/// before 6 names a missed event in the shape its markers had (`legacy`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "verdict", from = "legacy::RawLabel")]
pub enum Label {
    /// The marker at `at` is a real event.
    Correct { at: TimeSpan },
    /// The marker at `at` is not a real event.
    Wrong { at: TimeSpan },
    /// A real event at `at` that no marker shows, by the id of its kind.
    Missed { at: TimeSpan, kind: String },
    /// The user deleted the auto clip.
    Deleted,
    /// The user kept the auto clip (favourite, trim or export).
    Kept,
}

/// Which one of a clip's two versions stayed beside it when Backspin was interrupted while it put one
/// in the place of the other (`bsp_store::library::proven`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interrupted {
    /// The clip as it was before the change.
    Before,
    /// The clip as it was to become.
    After,
}

/// The sidecar JSON of one clip or recording. Reading one fills in the kinds its markers need
/// and its file lacks ([`kinds`], Files without entries), which is why the two serde traits are
/// written out below the type: the derived code is the type's own, and the traits wrap it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Sidecar {
    pub version: u32,
    pub id: ClipId,
    pub game: GameId,
    /// The game's name when the clip was saved, so a clip of a game the catalog no longer
    /// knows still shows a real name.
    pub game_name: String,
    pub kind: ClipKind,
    /// When the clip was made: saved, asked for, cut out of another one or exported.
    pub created: WallTime,
    /// When its first picture was taken. The recorder writes it; whoever cuts from the clip's start
    /// moves it along ([`Sidecar::cut_to`]). `None` where nobody knows it: a clip from before
    /// it was kept, a video put together from parts. Nothing reckons it from `created`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub began: Option<WallTime>,
    pub duration: TimeSpan,
    pub video: VideoInfo,
    #[serde(default)]
    pub audio: Vec<AudioTrackInfo>,
    /// The events inside the clip ([`marker`]). Set them with [`Sidecar::mark`] or
    /// [`Sidecar::keep_markers`], which keep [`Sidecar::kinds`] in step.
    #[serde(default, deserialize_with = "marker::read_list")]
    pub markers: Vec<ClipMarker>,
    /// What the kinds of the markers are, once per kind ([`kinds`]); the recorder writes them
    /// from the game's declarations when it cuts the clip. Every reader of a marker's words,
    /// mark or weight reads them here.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "kinds::read_list")]
    pub kinds: Vec<MarkerKind>,
    /// The clip's title: the one a source gave the moment the clip holds when it was saved (a
    /// KovaaK's highscore's scenario and score), until the user renames it.
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub favourite: bool,
    /// The in and out points an older version of the app kept here instead of cutting the
    /// file. Nothing writes it any more: a trim is saved into a file, the clip's own or a new
    /// one, and cutting the clip's own clears it. A sidecar that carries one still reads, and
    /// the editor opens that clip with these points set and unsaved. That is its only
    /// reader: the picture, the hover preview and every other reader take the whole file.
    #[serde(default)]
    pub trim: Option<Trim>,
    #[serde(default)]
    pub labels: Vec<Label>,
    /// The clip this one was exported from.
    #[serde(default)]
    pub source_clip: Option<ClipId>,
    /// The user's tags in their one spelling ([`tags`]); only the app writes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The facts of the clip's game session, at most one of each kind in the kinds' order
    /// ([`facets`]); the recorder writes them when it saves the clip. Read them through
    /// [`Sidecar::facet`], which also knows what an older clip states.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "facets::read_list"
    )]
    pub facets: Vec<Facet>,
    /// The clip's copies elsewhere, one per add-on and target ([`copy`]); only an add-on adds
    /// or changes its own. Reads the `cloud` list of version 3 and 4 as well.
    #[serde(
        default,
        alias = "cloud",
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "copy::read_list"
    )]
    pub copies: Vec<ClipCopy>,
    /// The clip's own input overlay ([`overlay`]); `None` follows the game's default
    /// (`crate::settings::OverlaySettings::of_clip`). Only the app writes it.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "overlay::read")]
    pub overlay: Option<InputOverlay>,
    /// The user brought the clip back to this PC from a copy (a clip brought back is
    /// pinned): retention and an add-on's automatic upload leave it alone until the user
    /// uploads it or removes it from this PC by hand. An add-on writes it, and the app's move of
    /// clips for a video that stays here (`bsp_store::library::patch_brought_back`). A clip that stayed
    /// after an interrupted change has it from the start ([`Self::interrupted`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub brought_back: bool,
    /// The add-ons whose copy of the clip the user moved to another place: their automatic
    /// uploads leave the clip alone, or the copy would come back where the user took it from
    /// (`bsp_cloud::plan`). The app sets an add-on here before it asks for the delete of its
    /// copy; a copy the add-on records again, which only the user's own upload makes, takes it
    /// out (`bsp_store::library::patch_copy`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moved_from: Vec<AddonId>,
    /// The clip is the other version of `source_clip`, which nobody but the user can throw away: its
    /// title and its details say so. The user's own name for it takes this out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupted: Option<Interrupted>,
    /// The clip has no input track any more, and none of before may come back: the user removed the
    /// input data, or its video was replaced by one no track fits (`bsp_store::library::input`).
    /// A storage add-on deletes the track beside its copy and brings none back; a track that is
    /// merely missing here comes back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub input_removed: bool,
    /// What add-ons know about the clip, by `<add-on>/<name>`, each the bytes of its fact in
    /// base64. Every writer keeps them as they are and nobody but the add-on reads one: a fact
    /// outlives the add-on that wrote it. The add-on host writes one for its add-on, the recorder
    /// those that were true at the clip's cut.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ext: BTreeMap<String, String>,
    /// The collections the user put the clip in by hand before an add-on kept them
    /// (`crate::collection`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<CollectionId>,
    /// The round states the game reported while the recording ran ([`course`]); the recorder
    /// writes them, a part of the file keeps its share ([`Sidecar::keep_course`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<RoundMark>,
    /// The matches the game played while the recording ran, each with its facets ([`course`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matches: Vec<MatchMark>,
}

impl Serialize for Sidecar {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Sidecar {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut sidecar = Self::deserialize(deserializer)?;
        kinds::complete(&mut sidecar.kinds, &sidecar.markers, &[]);
        Ok(sidecar)
    }
}

impl Sidecar {
    /// Says that the clip lost `from` at its start and is `length` long now, as the trimmer reports
    /// it: it begins with a later picture, and its films move along with its pictures.
    pub fn cut_to(&mut self, from: TimeSpan, length: TimeSpan) {
        self.began = self.began.map(|began| began + from);
        self.duration = length;
        if let Some(overlay) = &mut self.overlay {
            overlay.films.cut_to(from, length);
        }
    }

    /// The pictures and videos of the look the clip has of its own, whose files lie beside it
    /// ([`overlay::films`]). One that follows another look has none, whatever it shows.
    pub fn films(&self) -> &Films {
        static NONE: Films = Films { all: Vec::new(), order: Vec::new() };
        self.overlay.as_ref().map_or(&NONE, |own| &own.films)
    }

    /// Keeps the course of the part `start` to `end` of the file, moved to the part's first
    /// frame (`course::within`).
    pub fn keep_course(&mut self, start: TimeSpan, end: TimeSpan) {
        self.rounds = course::within(&self.rounds, start, end);
        self.matches = course::within(&self.matches, start, end);
    }

    /// Makes the events `marked` the clip's markers, each at its offset from the clip's first
    /// frame: what the recorder does when it cuts a clip. Every marker is described by its
    /// event's own definition; `declared`, the kinds of the clip's game, gives a kind the kinds
    /// it counts as and the streak over it ([`kinds::describe`]).
    pub fn mark(&mut self, marked: &[(Event, TimeSpan)], declared: &[&'static EventDef]) {
        let markers: Vec<ClipMarker> =
            marked.iter().map(|(event, at)| ClipMarker::of_event(event, *at)).collect();
        let mut known: Vec<MarkerKind> = Vec::new();
        for (event, _) in marked {
            if kinds::find(&known, event.kind.id()).is_none() {
                known.push(MarkerKind::of_def(event.kind.def(), declared));
            }
        }
        known.extend(kinds::declared(declared));
        self.kinds = kinds::describe(&markers, &known);
        self.markers = markers;
    }

    /// Makes `markers` the clip's, described by the entries the clip holds: what an edit that
    /// keeps some of the clip's markers does. A kind the clip has no entry for takes the legacy
    /// table's.
    pub fn keep_markers(&mut self, markers: Vec<ClipMarker>) {
        self.kinds = kinds::describe(&markers, &self.kinds);
        self.markers = markers;
    }

    /// The title the clip's events give it ([`title`]).
    pub fn event_title(&self) -> Option<String> {
        event_title(&self.markers, &self.kinds, self.kind)
    }

    /// The title the library shows: the user's or its source's, else the one its events give
    /// it, else the kind's label. One of two versions says which one it is ([`Self::interrupted`]).
    pub fn shown_title(&self) -> String {
        let own = self.title.as_deref().map(str::trim).filter(|t| !t.is_empty());
        let title = own.map(str::to_owned).or_else(|| self.event_title());
        let title = title.unwrap_or_else(|| self.kind.label().to_owned());
        match self.interrupted {
            None => title,
            Some(Interrupted::Before) => t!("version.before", title),
            Some(Interrupted::After) => t!("version.after", title),
        }
    }

    /// The clip's facet of `kind`, as the library shows and filters it: the one its file holds,
    /// else the one its older fields state exactly ([`facets`], Clips from before the facets).
    /// `video_path` is the clip's file, whose name tells whether the title is still its source's.
    pub fn facet(&self, kind: FacetKind, video_path: &Path) -> Option<&str> {
        let held = self.facets.iter().find(|facet| facet.kind == kind);
        held.map(|facet| facet.value.as_str()).or_else(|| facets::stated(self, kind, video_path))
    }

    /// The copy of `addon` on its target `target`.
    pub fn copy_on(&self, addon: &str, target: &str) -> Option<&ClipCopy> {
        self.copies.iter().find(|copy| copy.is_of(addon, target))
    }

    /// A copy that stands for the video, on any target: with one, the clip may live on without
    /// its video here.
    pub fn standing_copy(&self) -> Option<&ClipCopy> {
        self.copies.iter().find(|copy| copy.stands_for_video)
    }

    /// Records `copy`, in place of an older copy of the same add-on on the same target.
    pub fn record_copy(&mut self, copy: ClipCopy) {
        let own = |held: &&mut ClipCopy| held.is_of(copy.addon.as_str(), &copy.target);
        match self.copies.iter_mut().find(own) {
            Some(held) => *held = copy,
            None => self.copies.push(copy),
        }
    }

    /// Removes the copy of `addon` on its target `target`; whether there was one.
    pub fn remove_copy(&mut self, addon: &str, target: &str) -> bool {
        let before = self.copies.len();
        self.copies.retain(|copy| !copy.is_of(addon, target));
        self.copies.len() != before
    }

    /// Every facet of the clip ([`Sidecar::facet`]), in the kinds' order.
    pub fn shown_facets<'a>(
        &'a self,
        video_path: &'a Path,
    ) -> impl Iterator<Item = (FacetKind, &'a str)> + 'a {
        FacetKind::ALL
            .into_iter()
            .filter_map(move |kind| self.facet(kind, video_path).map(|value| (kind, value)))
    }
}

/// The characters of `text` with every character Windows forbids in a file name (the reserved
/// `<>:"/\|?*` and control characters) replaced by `_`, one for one. The single home of that
/// rule: clip stems here, titles in `bsp-store`.
pub fn file_name_chars(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().map(|ch| {
        if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || ch.is_control() {
            '_'
        } else {
            ch
        }
    })
}

/// Characters of an event title a file name keeps (path length limits; a title is far shorter).
const MAX_FILE_TITLE_CHARS: usize = 60;
/// Characters of a clip's own title a new file's name keeps: a KovaaK's scenario name runs to about
/// 52 characters, its score 7 more \[measured\].
const MAX_FILE_NAMED_CHARS: usize = 100;

/// The file stem `<game> <yyyy-mm-dd hh-mm-ss> <what happens>` in local time (rule `desktop`),
/// with characters Windows forbids in file names replaced by `_`. "What happens" is the clip's
/// `title` when it has one (a source named its moment: a KovaaK's highscore's scenario and
/// score), else the [`event_title`] of `markers` and the `kinds` that describe them, else the
/// kind's label. A long recording is named when it starts, before its events, so it always keeps
/// its label. The words are English in every language, so a folder reads alike after a switch.
pub fn clip_file_stem(
    game_name: &str,
    local: WallTime,
    kind: ClipKind,
    title: Option<&str>,
    (markers, kinds): (&[ClipMarker], &[MarkerKind]),
) -> String {
    let c = local.to_civil();
    let game = file_game(game_name);
    let title = title.filter(|title| !title.trim().is_empty()).map(file_title);
    let what = match (kind, title) {
        (ClipKind::Recording, _) => file_words(kind.text().source(), usize::MAX),
        (_, Some(title)) => title,
        (_, None) => match bsp_i18n::in_english(|| event_title(markers, kinds, kind)) {
            Some(title) => file_words(&title, MAX_FILE_TITLE_CHARS),
            None => file_words(kind.text().source(), usize::MAX),
        },
    };
    format!(
        "{game} {:04}-{:02}-{:02} {:02}-{:02}-{:02} {what}",
        c.year, c.month, c.day, c.hour, c.minute, c.second
    )
}

/// A game's name as a clip's file name starts with it ([`clip_file_stem`]).
fn file_game(game_name: &str) -> String {
    file_words(game_name, usize::MAX)
}

/// A clip's own title as its first file name ends with it ([`clip_file_stem`]).
fn file_title(title: &str) -> String {
    file_words(title.trim(), MAX_FILE_NAMED_CHARS)
}

/// At most `limit` characters of `text` as a part of a file name: [`file_name_chars`], without
/// spaces around it and dots after it.
fn file_words(text: &str, limit: usize) -> String {
    let mapped: String = file_name_chars(text).take(limit).collect();
    mapped.trim().trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests;
