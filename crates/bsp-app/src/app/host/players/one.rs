//! One of the players on a page, and the one of them that has a clip open.

use std::path::PathBuf;

use backspin_contract::clip::{ClipId, Span, millis};
use backspin_contract::view::{Played, PlayerNow};
use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::ByteSize;
use egui::Id;
use ui_editor::Remote;
use ui_library::Library;
use ui_player::{Speed, Turn};
use ui_view::Run;

use super::super::library_id;
use super::span;

/// What a view shows and about what, and what it calls its player.
pub(super) type Name = (Id, String);

/// One of the players on the page.
pub(super) struct One {
    pub(super) clip: ClipId,
    /// Where it stands; the open one has a newer time once its clip is there.
    pub(super) at: TimeSpan,
    pub(super) speed: Speed,
    /// How often the user took it somewhere ([`PlayerNow::jumps`]).
    pub(super) jumps: u32,
    /// The same for the view ([`PlayerNow::brought`]).
    pub(super) brought: u32,
}

impl One {
    pub(super) fn new(own: &Played) -> Self {
        let (at, speed) = (span(own.at.secs()), Speed::NORMAL);
        Self { clip: own.clip, at, speed, jumps: 0, brought: 0 }
    }

    /// The time of its still; at the start it is the clip's own picture.
    pub(super) fn still(&self) -> Option<Span> {
        (self.at > TimeSpan::ZERO).then(|| millis(self.at.as_millis()))
    }

    pub(super) fn now(&self) -> PlayerNow {
        let &Self { at, speed, jumps, brought, .. } = self;
        let (at, speed) = (at.as_secs_f64(), speed.times());
        PlayerNow { at, jumps, brought, speed, ..PlayerNow::default() }
    }
}

/// The one that has the player.
pub(super) struct Open {
    pub(super) name: Name,
    /// The run of the add-on that shows it.
    pub(super) run: Run,
    /// The turn in which the user had it do something last. What is still to come is for that.
    pub(super) turn: Turn,
    /// Its clip is still to be looked up.
    pub(super) is_new: bool,
    /// It plays as soon as it can.
    pub(super) plays: bool,
    /// It plays a part that repeats: then its end is not the end of the play.
    pub(super) goes_round: bool,
    /// So many pictures the user went on, or back, before its clip was there to count them: one after the
    /// other, for the clip's ends hold them. One for each time they changed the direction.
    pub(super) steps: Vec<i32>,
    /// Its still until the first picture is there.
    pub(super) still: Option<Span>,
    /// What was opened; none for a clip that was gone.
    pub(super) file: Option<File>,
    /// The copy it plays, while its video is not on this PC.
    pub(super) copy: Option<Remote>,
}

/// The file of a clip as the library had it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct File {
    pub(super) path: PathBuf,
    pub(super) size: ByteSize,
    pub(super) modified: WallTime,
    pub(super) is_here: bool,
}

impl File {
    pub(super) fn of(library: &Library, clip: ClipId) -> Option<Self> {
        let entry = library.entry(library_id(clip)?)?;
        let is_here = library.is_here(entry.id);
        Some(Self {
            path: entry.video_path.clone(),
            size: entry.size,
            modified: entry.modified,
            is_here,
        })
    }
}
