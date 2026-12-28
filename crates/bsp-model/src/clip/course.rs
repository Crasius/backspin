//! A long recording's course: the round states and the matches its game reported
//! while it ran, each at its offset from the recording's first frame
//! ([`Sidecar::rounds`](super::Sidecar::rounds), [`Sidecar::matches`](super::Sidecar::matches)).
//! The split of a recording into clips groups by the rounds as live auto clips do and names
//! each clip by the facets of its match (`bsp_policy::split`).
//!
//! - **A round state** is stored when it changes: a source that repeats the state with every
//!   payload (CS2's GSI) leaves one entry per change.
//! - **A match** is stored when its facets begin (a new map or mode, `crate::clip::facets`).
//! - **What the recording started in**: the latest state and match before the first frame stand
//!   at offset zero, so a recording that starts in the middle of a round knows it.
//! - **A part of the file** (a trimmed save, a cut, a split's clip) keeps the entries inside its
//!   span, moved to its own first frame, and what stood at the span's start at zero
//!   ([`within`]).
//!
//! - **A joined file** (a match's highlights) shows moments one after another that were not played
//!   so: each part says when its first picture was played, so what counts time in the game
//!   (`super::streaks`) does not count the file's.
//!
//! Stored shape: `{"at": <offset>, "state": "playing" | "over"}`, `{"at": <offset>, "facets":
//! [...]}` and `{"at": <offset>, "played": <unix ms>}`; a clip without a course writes no list.

use serde::{Deserialize, Serialize};

use super::Facet;
use crate::event::RoundState;
use crate::time::{TimeSpan, WallTime};

/// A round state from `at` on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundMark {
    pub at: TimeSpan,
    pub state: RoundState,
}

/// A match from `at` on, with its facets (its map and mode).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchMark {
    pub at: TimeSpan,
    pub facets: Vec<Facet>,
}

/// A part of a joined file from `at` on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartMark {
    pub at: TimeSpan,
    /// When its first picture was played.
    pub played: WallTime,
}

/// Something of the course that stands from its time on.
pub trait Mark: Clone {
    fn at(&self) -> TimeSpan;
    #[must_use]
    fn moved(self, at: TimeSpan) -> Self;
}

impl Mark for RoundMark {
    fn at(&self) -> TimeSpan {
        self.at
    }

    fn moved(self, at: TimeSpan) -> Self {
        Self { at, ..self }
    }
}

impl Mark for MatchMark {
    fn at(&self) -> TimeSpan {
        self.at
    }

    fn moved(self, at: TimeSpan) -> Self {
        Self { at, ..self }
    }
}

impl Mark for PartMark {
    fn at(&self) -> TimeSpan {
        self.at
    }

    fn moved(self, at: TimeSpan) -> Self {
        Self { at, ..self }
    }
}

/// The marks of `marks` (in time order) for the part `start` to `end` of the file: the one that
/// stood at `start` at zero, then those inside the part, each moved to its offset from `start`
/// (module doc).
pub fn within<M: Mark>(marks: &[M], start: TimeSpan, end: TimeSpan) -> Vec<M> {
    let standing = marks.iter().rev().find(|mark| mark.at() <= start);
    let inside = marks.iter().filter(|mark| mark.at() > start && mark.at() < end);
    standing
        .map(|mark| mark.clone().moved(TimeSpan::ZERO))
        .into_iter()
        .chain(inside.map(|mark| mark.clone().moved(mark.at() - start)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{RoundMark, within};
    use crate::event::RoundState::{Over, Playing};
    use crate::time::TimeSpan;

    fn round(secs: i64, state: crate::event::RoundState) -> RoundMark {
        RoundMark { at: TimeSpan::from_secs(secs), state }
    }

    #[test]
    fn a_part_keeps_the_state_it_starts_in_and_the_changes_inside_it() {
        let rounds = [round(0, Playing), round(100, Over), round(110, Playing), round(200, Over)];
        let part = within(&rounds, TimeSpan::from_secs(105), TimeSpan::from_secs(150));
        assert_eq!(part, [round(0, Over), round(5, Playing)]);
        let whole = within(&rounds, TimeSpan::ZERO, TimeSpan::from_secs(300));
        assert_eq!(whole, rounds);
        assert_eq!(within(&rounds[1..], TimeSpan::ZERO, TimeSpan::from_secs(50)), Vec::new());
    }
}
