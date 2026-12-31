//! One open clip's state on the stage: its entry and title, the neighbours the app handed in, the
//! frame grid, the user's start and end points, the moments, and what is in progress (a drag on the
//! strip, the pointer resting on it, the Name field, a new tag, the delete question). It lives from
//! [`super::Editor::open`] to the next open or close.
//!
//! The text the pages write every frame is made here once (the meta line, the neighbours'
//! tooltips, the moments, the details) or rewritten into the same buffer only when its value
//! changes ([`TimeText`], [`Readout`]), so a frame allocates no string (UR-02).

use std::sync::Arc;

use bsp_i18n::{language, t};
use bsp_model::clip::Trim;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::library::ClipEntry;
use egui::{Id, Rangef};
use ui_player::Turn;

use super::jobs::OpKind;
use super::overlay::Overlay;
use super::{Neighbour, Shows};
use crate::logic::frames::Grid;
use crate::logic::moments::{self, Group, Moment, Tells};
use ui_widgets::time_text::tenths;

use crate::logic::timecode::{self, Form, TimeText};
use crate::logic::trim::TrimRange;
use crate::logic::words::{self, Step};

/// What a press on the strip holds while the pointer is down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Grab {
    /// Trim's start handle.
    Start,
    /// Trim's end handle.
    End,
    /// The playhead, following the pointer.
    Scrub,
}

/// Where "Trim this clip" stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cut {
    Idle,
    /// The question is open; `is_new` on the frame it opens.
    Asking {
        is_new: bool,
    },
    /// The clip's video is being replaced: the player is closed meanwhile.
    Writing,
}

/// A press on the strip that moves something, and the range before it (Escape puts it back,
/// UI-07).
#[derive(Clone, Copy, Debug)]
pub(super) struct Drag {
    pub grab: Grab,
    pub before: TrimRange,
    pub was_legacy: bool,
    pub position: TimeSpan,
    pub offset: f32,
    /// Where the strip was across the window: a time under the pointer means something there only.
    pub across: Rangef,
}

/// The pointer over the strip: where, and since when it rests there (UI-05: the popup waits for
/// a dwell; a pointer flying over shows nothing).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Hover {
    /// The fraction of the clip under the pointer, while it is over the strip.
    pub at: Option<f32>,
    /// The input time the pointer came to rest at `at`.
    pub since: f64,
}

/// Where the delete stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Delete {
    Idle,
    /// The question is open; `is_new` on the frame it opens.
    Asking {
        is_new: bool,
    },
    /// The delete is being written: the player is closed meanwhile.
    Writing,
}

/// Whether the first frame is on screen yet (US-03).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Reveal {
    /// Since the input time of the first frame drawn.
    Waiting {
        since: Option<f64>,
    },
    Shown,
}

/// Where an open clip's run stands, for playing on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Course {
    /// Play once the player is ready: the clip before it played. Not once the user did something with
    /// another player since that turn.
    PlayWhenReady(Turn),
    /// As the user and the player move it.
    Plays,
}

/// The Name field: its text while the user edits it.
#[derive(Default)]
pub(super) struct Name {
    pub text: String,
    /// The field's id, for F2.
    pub id: Option<Id>,
    /// The field takes the keyboard on the next frame (F2, UI-04).
    pub wants_focus: bool,
    /// The field had the keyboard last frame: its text is the user's, not the title.
    pub is_editing: bool,
}

/// A line written from times, rewritten only when one of its shown units changes.
#[derive(Default)]
pub(super) struct Readout {
    shown: Option<(i64, i64)>,
    text: String,
}

impl Readout {
    /// `"{position} / {duration}"` in the clock's form (the Viewer's time).
    pub fn of(&mut self, position: TimeSpan, duration: TimeSpan) -> &str {
        let key = (position.as_millis().max(0) / 1000, duration.as_millis().max(0) / 1000);
        if self.shown != Some(key) {
            self.text = format!("{} / {}", timecode::clock(position), timecode::clock(duration));
            self.shown = Some(key);
        }
        &self.text
    }

    /// `"{start} to {end}"` in tenths (the full-screen trim bar, "0:51.2 to 1:02.0").
    pub fn span(&mut self, start: TimeSpan, end: TimeSpan) -> &str {
        let key = (start.as_millis().max(0) / 100, end.as_millis().max(0) / 100);
        if self.shown != Some(key) {
            self.text = t!("time.span", start = tenths(start), end = tenths(end));
            self.shown = Some(key);
        }
        &self.text
    }

    /// `"{seconds} s"` in tenths (the full-screen trim bar's length, "10.8 s").
    pub fn seconds(&mut self, length: TimeSpan) -> &str {
        let tenths = length.as_millis().max(0) / 100;
        if self.shown != Some((tenths, 0)) {
            let seconds = format!("{}{}{}", tenths / 10, language().decimal, tenths % 10);
            self.text = t!("time.seconds", seconds);
            self.shown = Some((tenths, 0));
        }
        &self.text
    }

    /// `"{word} {time}"` with the time in hundredths (Trim's handle popup, "Start 0:12.40").
    pub fn labelled(&mut self, word: &str, at: TimeSpan, slot: i64) -> &str {
        let key = (at.as_millis().max(0) / 10, slot);
        if self.shown != Some(key) {
            self.text = format!("{word} {}", timecode::hundredths(at));
            self.shown = Some(key);
        }
        &self.text
    }
}

/// The times the pages write, each in its own buffer.
pub(super) struct Texts {
    pub time: Readout,
    pub position: TimeText,
    pub hover: TimeText,
    pub popup: Readout,
    pub start: TimeText,
    pub end: TimeText,
    pub length: TimeText,
    pub new_size: (Option<i64>, String),
    /// The full-screen trim bar's kept part and its length.
    pub kept: Readout,
    pub kept_length: Readout,
}

impl Default for Texts {
    fn default() -> Self {
        Self {
            time: Readout::default(),
            position: TimeText::new(Form::Clock),
            hover: TimeText::new(Form::Clock),
            popup: Readout::default(),
            start: TimeText::new(Form::Hundredths),
            end: TimeText::new(Form::Hundredths),
            length: TimeText::new(Form::Hundredths),
            new_size: (None, String::new()),
            kept: Readout::default(),
            kept_length: Readout::default(),
        }
    }
}

/// The Viewer's details, made once per clip.
#[derive(Default)]
pub(super) struct Details {
    pub length: String,
    pub size: String,
    pub saved_by: String,
}

/// The side panel of a clip: it starts at its top the first time it shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Aside {
    New,
    Shown,
}

pub(super) struct Session {
    pub entry: ClipEntry,
    /// What the clip's copies do now, as the app last said (`Editor::set_copy_line`).
    pub copy_line: Option<super::viewer::CopyLine>,
    /// The title the library shows for the clip; a rename replaces it.
    pub title: String,
    /// A rename being written: shown dimmed until it lands.
    pub pending_title: Option<String>,
    /// A favourite being written: the button says it until it lands.
    pub pending_favourite: Option<bool>,
    /// The clips before and after it in the library's order (US-02), and their buttons' tips.
    pub neighbours: [Option<Neighbour>; 2],
    pub neighbour_tips: [String; 2],
    /// The neighbours' game, day and length, for the full-screen previews and the end card:
    /// "Counter-Strike 2, Saturday 23:34, 0:30".
    pub neighbour_meta: [String; 2],
    /// The game and when, after the Viewer's title.
    pub meta: String,
    /// The clip's events, after Trim's title.
    pub events: String,
    /// The Viewer's "12 of 418": where the clip stands in the library's order and filter.
    /// The clip's place among the listed ones and their number, and "3 of 12".
    pub place_at: Option<(usize, usize)>,
    pub place: String,
    pub details: Details,
    /// Where the clip's run stands (module doc of `super`, Playing on).
    pub course: Course,
    /// What the picture showed in the last frame drawn.
    pub shows: Shows,
    pub grid: Grid,
    /// Whether the grid holds the file's counted frames, not the sidecar's estimate.
    pub is_counted: bool,
    /// Trim's start and end. They are saved only by Trim's two saves; the whole clip until the user
    /// sets one (or the points an older version kept in the sidecar, or the ones the stage kept
    /// when the user left the clip, [`Self::rest`]).
    pub range: TrimRange,
    /// Points only the dedicated editor shows on legacy clips.
    pub legacy: bool,
    /// The clip's moments with what add-ons tell about them ([`Self::told`]).
    pub moments: Vec<Moment>,
    /// What add-ons tell on the clip's time.
    pub told: Vec<Tells>,
    /// The moments at one time each (`moments`, Groups).
    pub groups: Vec<Group>,
    /// Trim's keep switches, one per audio track: what both saves keep.
    pub keep: Vec<bool>,
    pub drag: Option<Drag>,
    pub hover: Hover,
    pub name: Name,
    pub aside: Aside,

    pub delete: Delete,
    pub cut: Cut,
    pub reveal: Reveal,
    /// The user's track levels were applied to the player's tracks.
    pub has_levels: bool,
    pub texts: Texts,
    /// The clip's input overlay; `None` for a clip without input data (`super::overlay`).
    pub overlay: Option<Overlay>,
}

impl Session {
    /// Whether the user's input was recorded beside the clip.
    pub(super) fn has_track(&self) -> bool {
        self.overlay.as_ref().is_some_and(|overlay| overlay.layer.has_track())
    }

    /// The session of `entry` titled `title` at `place` in the library, with its `neighbours`, read
    /// at `now` in the user's time zone at `offset_minutes`.
    pub fn new(
        (entry, title, place): (ClipEntry, String, Option<(usize, usize)>),
        neighbours: [Option<Neighbour>; 2],
        now: WallTime,
        offset_minutes: i32,
    ) -> Self {
        let sidecar = &entry.sidecar;
        let grid = Grid::estimate(sidecar.video.frame_rate, sidecar.duration);
        let range = TrimRange::from_saved(sidecar.trim, &grid);
        let mut session = Self {
            meta: String::new(),
            events: String::new(),
            place_at: place,
            place: String::new(),
            details: Details::default(),
            course: Course::Plays,
            shows: Shows::Nothing,
            grid,
            is_counted: false,
            range,
            legacy: sidecar.trim.is_some(),
            groups: Vec::new(),
            moments: Vec::new(),
            told: Vec::new(),
            keep: vec![true; sidecar.audio.len()],
            drag: None,
            hover: Hover::default(),
            name: Name::default(),
            aside: Aside::New,

            delete: Delete::Idle,
            cut: Cut::Idle,
            reveal: Reveal::Waiting { since: None },
            has_levels: false,
            texts: Texts::default(),
            overlay: None,
            neighbour_tips: Default::default(),
            neighbour_meta: Default::default(),
            entry,
            copy_line: None,
            title,
            pending_title: None,
            pending_favourite: None,
            neighbours,
        };
        session.write_words(now, offset_minutes);
        session
    }

    /// Writes the words it keeps: when it opens, and again in another language.
    pub fn write_words(&mut self, now: WallTime, offset_minutes: i32) {
        let sidecar = &self.entry.sidecar;
        self.meta = words::meta(&sidecar.game_name, sidecar.created, now, offset_minutes);
        self.events = words::events(sidecar);
        self.place = self.place_at.map(|(at, of)| t!("place", at, of)).unwrap_or_default();
        self.details = Details {
            length: timecode::clock(sidecar.duration),
            size: self.entry.size.to_string(),
            saved_by: words::saved_by(sidecar),
        };
        self.gather_moments();
        let tip = |step: Step| {
            let neighbour = self.neighbours[step.slot()].as_ref();
            words::neighbour_tip(step, neighbour.map(|neighbour| neighbour.title.as_str()))
        };
        let around = |step: Step| {
            self.neighbours[step.slot()].as_ref().map_or_else(String::new, |neighbour| {
                let sidecar = &neighbour.entry.sidecar;
                let meta = words::meta(&sidecar.game_name, sidecar.created, now, offset_minutes);
                format!("{meta}, {}", timecode::clock(sidecar.duration))
            })
        };
        self.neighbour_tips = [tip(Step::Previous), tip(Step::Next)];
        self.neighbour_meta = [around(Step::Previous), around(Step::Next)];
        self.texts = Texts::default();
        if let Some(overlay) = &mut self.overlay {
            overlay.write_words();
        }
    }

    /// The strip's length: the presented video.
    pub fn duration(&self) -> TimeSpan {
        self.grid.end()
    }

    /// Takes the file's counted frames: the points move to the same frames of the exact grid,
    /// and a range over the whole clip stays over the whole clip.
    pub fn counted(&mut self, frames: usize) {
        let was_whole = self.range.is_full(&self.grid);
        self.grid = Grid::new(self.grid.rate(), frames);
        self.range = if was_whole { self.whole() } else { self.range.on(&self.grid) };
        self.is_counted = true;
    }

    /// Whether Trim holds a start or an end that no save wrote yet (UW-07: kept on leaving).
    pub fn has_unsaved(&self) -> bool {
        !self.range.is_full(&self.grid)
    }

    /// Legacy sidecar points belong to the explicit editor until the user edits them.
    pub fn inline_trim(&self) -> bool {
        self.has_unsaved() && !self.legacy
    }

    /// Begin from the range that was visible when the user grabbed the handle.
    pub fn begin_edit(&mut self, mode: super::Mode) {
        if self.legacy && mode == super::Mode::Viewer {
            self.range = self.whole();
        }
        self.legacy = false;
    }

    pub fn draft(&self) -> Option<Trim> {
        self.range.to_saved(&self.grid)
    }

    /// Takes the points the stage kept when the user left the clip.
    pub fn restore(&mut self, draft: Trim) {
        self.range = TrimRange::from_saved(Some(draft), &self.grid);
        self.legacy = false;
    }

    /// The whole clip: what the Viewer plays. A trim is in the file or nowhere.
    pub fn whole(&self) -> TrimRange {
        TrimRange::full(&self.grid)
    }

    /// Where Trim's points stand before the user moves them: the whole clip, or the points an older
    /// version kept in the sidecar (Old sidecars).
    pub fn rest(&self) -> TrimRange {
        TrimRange::from_saved(self.entry.sidecar.trim, &self.grid)
    }

    /// Drops the points the user set (Trim's Cancel).
    pub fn cancel(&mut self) {
        self.range = self.rest();
        self.legacy = self.entry.sidecar.trim.is_some();
        self.keep.fill(true);
        self.drag = None;
    }

    /// Whether the clip is a favourite, a pending change counted.
    pub fn is_favourite(&self) -> bool {
        self.pending_favourite.unwrap_or(self.entry.sidecar.favourite)
    }

    /// The title shown: a pending rename until it lands.
    pub fn shown_title(&self) -> &str {
        self.pending_title.as_deref().unwrap_or(&self.title)
    }

    /// The fraction of the clip `at` stands at.
    pub fn fraction(&self, at: TimeSpan) -> f32 {
        share(at, self.duration())
    }

    /// The time at `fraction` of the clip.
    pub fn time_at(&self, fraction: f32) -> TimeSpan {
        TimeSpan::from_secs_f64(self.duration().as_secs_f64() * f64::from(fraction.clamp(0.0, 1.0)))
    }

    /// A write of `op` landed or failed: what it held pending shows as the disk holds it.
    pub fn settled(&mut self, op: OpKind) {
        match op {
            OpKind::Rename => self.pending_title = None,
            OpKind::Favourite => self.pending_favourite = None,
            OpKind::Cut => self.cut = Cut::Idle,
            OpKind::Label
            | OpKind::Delete
            | OpKind::Overlay
            | OpKind::Films
            | OpKind::RemoveInput => {}
        }
    }

    /// Takes the entry a write left; the moments and title follow it.
    pub fn updated(&mut self, entry: ClipEntry) {
        if let Some(title) = entry.sidecar.title.clone() {
            self.title = title;
        }
        let (new, old) = (&entry.sidecar, &self.entry.sidecar);
        if new.markers != old.markers || new.kinds != old.kinds {
            self.entry = entry;
            self.gather_moments();
        } else {
            self.entry = entry;
        }
    }

    /// Takes what add-ons tell on the clip's time now.
    pub fn hear(&mut self, told: Vec<Tells>) {
        let is_same = |(new, old): (&Tells, &Tells)| Arc::ptr_eq(&new.content, &old.content);
        if told.len() != self.told.len() || !told.iter().zip(&self.told).all(is_same) {
            self.told = told;
            self.gather_moments();
        }
    }

    fn gather_moments(&mut self) {
        let sidecar = &self.entry.sidecar;
        let own = moments::of(&sidecar.markers, &sidecar.kinds);
        self.moments = moments::with_told(own, &sidecar.kinds, &self.told);
        self.groups = moments::groups(&self.moments);
    }
}

/// The fraction `at` is of `length`.
pub(super) fn share(at: TimeSpan, length: TimeSpan) -> f32 {
    let length = length.as_secs_f64();
    if length <= 0.0 { 0.0 } else { ui_theme::narrow((at.as_secs_f64() / length).clamp(0.0, 1.0)) }
}
