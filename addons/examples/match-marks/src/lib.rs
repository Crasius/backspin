//! What `match-timeline` takes from other add-ons. It and each of them use this small crate, so the
//! types are the same on both sides; nothing else of one is known to the other.
//!
//! A type that changes is another point: raise the number behind the `/`.

use backspin::prelude::*;

/// A match, by the number its game gave it.
#[data]
#[derive(Eq, PartialOrd, Ord)]
pub struct MatchId(pub u64);

/// Something that happened in a match.
#[data]
pub struct Happened {
    /// Since its start.
    pub at: Span,
    pub icon: Icon,
    pub says: String,
}

/// What an add-on knows of a match, for its timeline.
#[point("match-timeline.marks/1")]
pub type MatchMarks = fn(MatchId) -> Vec<Happened>;
