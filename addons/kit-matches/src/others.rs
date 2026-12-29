//! What an add-on that is no game reads of matches: of any game, from what stands on the clips.

use backspin::prelude::*;

use crate::known::{InMatch, Match, Outcome};

/// The longest a clip can have begun before its match: a recording of the whole game.
const EARLIER: Span = hours(12);
/// How long after a match its last clip may begin.
const LATER: Span = mins(5);

/// The match a clip is of, as its game's add-on wrote it there.
pub fn match_of(clip: &Clip) -> Option<Match> {
    let own: InMatch = clip.fact_from(&clip.game)?;
    Some(own.of)
}

/// The match all of these clips are of.
pub fn match_of_all(clips: &[Clip]) -> Option<Match> {
    let of = match_of(clips.first()?)?;
    let is_of = |clip: &Clip| match_of(clip).is_some_and(|own| own.id == of.id);
    clips.iter().all(is_of).then_some(of)
}

/// Every clip of the match `of` of `game`, the newest first.
pub fn clips_of(game: &str, of: &Match) -> Vec<Clip> {
    let near = clips::find().game(game).since(of.started - EARLIER).until(of.ended + LATER).all();
    near.into_iter().filter(|clip| match_of(clip).is_some_and(|own| own.id == of.id)).collect()
}

/// Instead of one clip all of its match; other clips as they are.
pub fn with_its_match(clips: Vec<Clip>) -> Vec<Clip> {
    let [clip] = &clips[..] else { return clips };
    match match_of(clip) {
        Some(of) => clips_of(&clip.game, &of),
        None => clips,
    }
}

/// `Ahri 12/3/9 · Victory`; without a result while there is none.
pub fn told(of: Match) -> String {
    let outcome = if of.outcome.is_told() { of.outcome } else { Outcome::Unknown };
    Match { outcome, ..of }.in_one_line()
}
