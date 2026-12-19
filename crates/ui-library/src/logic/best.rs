//! The best clip of a day: the one the wall shows as its 2x2 hero when the day holds at least
//! [`HERO_MIN`] clips. Clips rank by, in this order:
//!
//! 1. the user's star,
//! 2. the heavier clip: the weights of its moments by the clip's own kinds, summed
//!    (`bsp_model::clip::tally`). A streak's count adds only the events its markers lack, never a
//!    weight per count: a round of five kills weighs the same whether its game wrote a multi-kill
//!    with every kill or none at all,
//! 3. the newer clip.
//!
//! Pure on the sidecars, so the wall picks once when it lays a day out and keeps its pick while
//! the day is in view (US-04: a card in view never moves for a write), until a new clip of the
//! day ranks best (`crate::ui::grid::hero`).

use std::cmp::Ordering;

use bsp_model::clip::Sidecar;
use bsp_model::clip::tally::Tally;

/// The fewest clips a day needs for a hero.
pub const HERO_MIN: usize = 3;

/// What a clip ranks by, compared field by field (module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rank {
    favourite: bool,
    weight: u32,
    created_ms: i64,
}

/// The rank of the clip `sidecar` describes.
pub fn rank(sidecar: &Sidecar) -> Rank {
    Rank {
        favourite: sidecar.favourite,
        weight: Tally::of(&sidecar.markers, &sidecar.kinds).weight(),
        created_ms: sidecar.created.as_unix_millis(),
    }
}

/// The best of `day` (module doc), or `None` when the day holds fewer than [`HERO_MIN`] clips.
/// On a tie the first in `day`'s order wins.
pub fn best<'a>(day: impl IntoIterator<Item = &'a Sidecar>) -> Option<usize> {
    let ranks: Vec<Rank> = day.into_iter().map(rank).collect();
    if ranks.len() < HERO_MIN {
        return None;
    }
    let mut best: Option<(usize, Rank)> = None;
    for (place, rank) in ranks.into_iter().enumerate() {
        let is_better = best.is_none_or(|(_, top)| rank.cmp(&top) == Ordering::Greater);
        if is_better {
            best = Some((place, rank));
        }
    }
    best.map(|(place, _)| place)
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::{ClipKind, ClipMarker, Sidecar};

    use super::{HERO_MIN, best, rank};
    use crate::logic::tests::{clip, kill, marker, valued};

    fn sidecar(id: u128, markers: &[ClipMarker]) -> Sidecar {
        clip(id, "cs2", ClipKind::Auto, markers).sidecar
    }

    fn pick(day: &[Sidecar]) -> Option<usize> {
        best(day.iter())
    }

    #[test]
    fn a_day_needs_three_clips_for_a_hero() {
        let two = [sidecar(1, &[kill(true)]), sidecar(2, &[])];
        assert_eq!(pick(&two), None);
        assert_eq!(HERO_MIN, 3);
        let three = [sidecar(1, &[]), sidecar(2, &[kill(true)]), sidecar(3, &[])];
        assert_eq!(pick(&three), Some(1));
    }

    #[test]
    fn the_star_beats_every_kill() {
        let mut starred = sidecar(1, &[]);
        starred.favourite = true;
        let day = [sidecar(2, &[valued("multi_kill", 5)]), starred, sidecar(3, &[])];
        assert_eq!(pick(&day), Some(1));
    }

    /// The day's ranking by weight. A Counter-Strike 2 round of five kills holds a multi-kill with
    /// every kill after the first, five kills of THE FINALS hold none: both weigh five kills, so
    /// the newer one leads.
    #[test]
    fn the_heavier_clip_leads_and_a_streak_adds_no_weight_per_count() {
        let kills = |count: usize| vec![kill(false); count];
        let mut round = kills(5);
        round.extend((2..=5).map(|count| valued("multi_kill", count)));
        let finals = clip(2, "the-finals", ClipKind::Auto, &kills(5)).sidecar;
        let cs2 = sidecar(2, &round);
        assert_eq!(rank(&cs2), rank(&finals), "five kills either way");
        assert!(rank(&cs2) > rank(&sidecar(2, &kills(4))), "and more than four");
        let ace = sidecar(1, &[valued("multi_kill", 5)]);
        let four = sidecar(2, &[kill(true), kill(true), kill(true), kill(true)]);
        assert!(rank(&ace) > rank(&four), "a count alone stands for its kills");
        let two_heads = sidecar(3, &[kill(true), kill(true)]);
        let two_bodies = sidecar(4, &[kill(false), kill(false)]);
        assert!(rank(&two_heads) > rank(&two_bodies), "a headshot weighs more than a kill");
        let won = sidecar(7, &[kill(false), marker("round_win")]);
        let lone = sidecar(8, &[kill(false)]);
        assert!(rank(&won) > rank(&lone), "every moment adds its weight");
        let deaths = sidecar(8, &[kill(false), marker("death")]);
        assert_eq!(rank(&deaths), rank(&lone), "a death weighs nothing");
        let unknown = sidecar(8, &[kill(false), marker("a_kind_of_a_newer_build")]);
        assert_eq!(rank(&unknown), rank(&lone), "nor does a kind the clip does not describe");
        // `clip` places a higher id further back in time.
        let (newer, older) = (sidecar(10, &[kill(false)]), sidecar(11, &[kill(false)]));
        assert!(rank(&newer) > rank(&older), "the newer clip on a tie");
    }

    #[test]
    fn a_full_tie_keeps_the_first_in_the_day() {
        let same = sidecar(1, &[kill(false)]);
        assert_eq!(pick(&[same.clone(), same.clone(), same]), Some(0));
    }
}
