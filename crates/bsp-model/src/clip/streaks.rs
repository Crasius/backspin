//! The names players give kills in a row, read from a clip's own markers: the last kill of a run
//! carries the run's name.
//!
//! - **League of Legends** ("Double kill" to "Pentakill!"): the game's rule as far as times tell
//!   it. A kill at most [`NEXT`] after the one before goes on with the run, the fifth at most
//!   [`FIFTH`] after the fourth. A run ends at five; the next kill starts a new one.
//! - **Counter-Strike 2** ("2K" to "Ace", five or more): the kills of one round. A clip whose
//!   mode has no rounds ([`TIMED`]) counts the kills of one life, each at most [`NEXT`] after the
//!   one before. A run of one keeps the kill's own word ("Headshot").
//! - **A joined file** ([`Sidecar::parts`]) counts League of Legends' times as they were played,
//!   not as the file shows them. Counter-Strike 2's runs end with each part: a round or a life may
//!   have ended between two.
//! - The times are the recorder's, so a kill near a bound may fall on the other side than in the
//!   game.

use super::{FacetKind, Sidecar, kinds};
use crate::event::RoundState;
use crate::time::TimeSpan;
use bsp_i18n::t;

/// How long after a kill the next one still goes on with the run.
const NEXT: TimeSpan = TimeSpan::from_secs(10);
/// The same between League of Legends' fourth kill and the fifth.
const FIFTH: TimeSpan = TimeSpan::from_secs(30);
/// Counter-Strike 2's modes without rounds, as a clip's mode names them.
const TIMED: [&str; 2] = ["Deathmatch", "Arms Race"];

/// A run of kills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    /// The time of its first kill.
    pub from: TimeSpan,
    /// The time of its last kill.
    pub at: TimeSpan,
    pub kills: usize,
    pub name: &'static str,
}

/// Whether a marker of the kind `id` in `sidecar` is one of the user's kills.
pub fn is_kill(sidecar: &Sidecar, id: &str) -> bool {
    let kinds = &sidecar.kinds;
    let kind = kinds::find(kinds, id).filter(|kind| !kind.is_streak());
    kind.is_some_and(|kind| kinds::counts_as(kinds, kind, "kill"))
}

/// The named runs of the clip `sidecar` in time order; none for a game without such names.
pub fn of_clip(sidecar: &Sidecar) -> Vec<Run> {
    let times = |is: &dyn Fn(&str) -> bool| {
        let markers = sidecar.markers.iter().filter(|marker| is(&marker.kind));
        let mut times: Vec<TimeSpan> = markers.map(|marker| marker.at).collect();
        times.sort();
        times
    };
    let kills = times(&|kind| is_kill(sidecar, kind));
    match sidecar.game.as_str() {
        "league-of-legends" => league(&kills, |at, next| {
            let played = sidecar.played(at).zip(sidecar.played(next));
            played.map_or(next - at, |(at, next)| {
                TimeSpan::from_millis(next.as_unix_millis() - at.as_unix_millis())
            })
        }),
        "cs2" => {
            let parts = sidecar.parts.iter().map(|part| part.at);
            let mode = sidecar.facets.iter().find(|facet| facet.kind == FacetKind::Mode);
            if mode.is_some_and(|mode| TIMED.contains(&mode.value.as_str())) {
                let mut ends = times(&|kind| kind == "death");
                ends.extend(parts);
                return shooter(&kills, &ends, Some(NEXT));
            }
            let starts = sidecar.rounds.iter().filter(|round| round.state == RoundState::Playing);
            // Who died kills no more in the round, also when the clip does not state its rounds.
            let mut ends = times(&|kind| kind == "round_win" || kind == "death");
            ends.extend(starts.map(|round| round.at).chain(parts));
            shooter(&kills, &ends, None)
        }
        _ => Vec::new(),
    }
}

/// Runs by the time `apart` gives between two kills.
fn league(kills: &[TimeSpan], apart: impl Fn(TimeSpan, TimeSpan) -> TimeSpan) -> Vec<Run> {
    let bound = |run| if run == 4 { FIFTH } else { NEXT };
    let goes_on = |run, at, next| run < 5 && apart(at, next) <= bound(run);
    runs(kills, goes_on, |run| Some(league_name(run)))
}

/// What League of Legends calls the kill of the number `run` in a run.
pub fn league_name(run: usize) -> &'static str {
    match run {
        0 | 1 => t!("streaks.kill"),
        2 => t!("streaks.double"),
        3 => t!("streaks.triple"),
        4 => t!("streaks.quadra"),
        _ => t!("streaks.penta"),
    }
}

/// Runs that end at each of `ends`, and with `most` also at a longer time without a kill.
fn shooter(kills: &[TimeSpan], ends: &[TimeSpan], most: Option<TimeSpan>) -> Vec<Run> {
    let goes_on = |_, at, next| {
        most.is_none_or(|most| next - at <= most)
            // The kill that wins the round is still of it.
            && !ends.iter().any(|end| *end >= at && *end < next)
    };
    let name = |run| match run {
        1 => None,
        2 => Some("2K"),
        3 => Some("3K"),
        4 => Some("4K"),
        _ => Some("Ace"),
    };
    runs(kills, goes_on, name)
}

/// The runs of `kills` (in time order): `goes_on` says whether a run of so many kills, the last
/// at the first time, takes in the kill at the second.
fn runs(
    kills: &[TimeSpan],
    goes_on: impl Fn(usize, TimeSpan, TimeSpan) -> bool,
    name: impl Fn(usize) -> Option<&'static str>,
) -> Vec<Run> {
    let mut found = Vec::new();
    let (mut run, mut from) = (0, None);
    let mut left = kills.iter().copied().peekable();
    while let Some(at) = left.next() {
        run += 1;
        let first = *from.get_or_insert(at);
        if left.peek().is_some_and(|next| goes_on(run, at, *next)) {
            continue;
        }
        found.extend(name(run).map(|name| Run { from: first, at, kills: run, name }));
        (run, from) = (0, None);
    }
    found
}

/// The number of each of `kills` (in time order) in its run, as League of Legends counts.
pub fn in_a_row(kills: &[TimeSpan]) -> Vec<usize> {
    league(kills, |at, next| next - at).into_iter().flat_map(|run| 1..=run.kills).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{PartMark, RoundMark};
    use crate::game::GameId;
    use crate::time::WallTime;

    fn times(seconds: &[i64]) -> Vec<TimeSpan> {
        seconds.iter().map(|at| TimeSpan::from_secs(*at)).collect()
    }

    fn said(runs: &[Run]) -> Vec<(i64, &'static str)> {
        runs.iter().map(|run| (run.at.as_millis() / 1000, run.name)).collect()
    }

    fn named(seconds: &[i64]) -> Vec<(i64, &'static str)> {
        said(&league(&times(seconds), |at, next| next - at))
    }

    #[test]
    fn the_last_kill_of_a_run_carries_its_name() {
        assert_eq!(named(&[]), []);
        assert_eq!(named(&[5]), [(5, "Kill")]);
        assert_eq!(named(&[5, 15, 26]), [(15, "Double kill"), (26, "Kill")]);
        assert_eq!(named(&[1, 1, 2]), [(2, "Triple kill")], "two at one time");
    }

    #[test]
    fn a_run_knows_its_first_kill() {
        let runs = league(&times(&[5, 15, 26, 30]), |at, next| next - at);
        let ends: Vec<_> = runs.iter().map(|run| (run.from, run.at)).collect();
        let at = TimeSpan::from_secs;
        assert_eq!(ends, [(at(5), at(15)), (at(26), at(30))]);
    }

    #[test]
    fn only_the_fifth_kill_has_the_longer_time() {
        assert_eq!(named(&[0, 5, 10, 15, 45]), [(45, "Pentakill!")]);
        assert_eq!(named(&[0, 5, 10, 15, 46]), [(15, "Quadra kill"), (46, "Kill")]);
        assert_eq!(named(&[0, 5, 10, 21]), [(10, "Triple kill"), (21, "Kill")]);
        assert_eq!(named(&[0, 1, 2, 3, 4, 5]), [(4, "Pentakill!"), (5, "Kill")]);
    }

    #[test]
    fn each_kill_has_its_number_in_its_run() {
        assert_eq!(
            in_a_row(&times(&[0, 5, 10, 21, 22, 23, 24, 50, 51])),
            [1, 2, 3, 1, 2, 3, 4, 5, 1]
        );
    }

    /// Regression: a highlights video of single kills five seconds apart read "Pentakill!".
    #[test]
    fn moments_joined_in_one_file_are_no_run() {
        let kills: Vec<_> = [3, 8, 13, 18, 23].map(|at| ("kill", at)).into();
        let mut joined = cs2("Deathmatch", &kills);
        let part = |at: i64, played: i64| PartMark {
            at: TimeSpan::from_secs(at),
            played: WallTime::from_unix_millis(played * 1000),
        };
        // The second and the third were played nine seconds apart, the others minutes.
        joined.parts =
            vec![part(0, 100), part(5, 300), part(10, 309), part(15, 600), part(20, 900)];
        assert_eq!(said(&of_clip(&joined)), [], "what lies between two parts is not known here");
        joined.game = GameId::new("league-of-legends");
        let runs = [(3, "Kill"), (13, "Double kill"), (18, "Kill"), (23, "Kill")];
        assert_eq!(said(&of_clip(&joined)), runs);
        // A cut keeps when each part was played.
        joined.keep_course(TimeSpan::from_secs(7), TimeSpan::from_secs(17));
        assert_eq!(joined.parts, [part(0, 302), part(3, 309), part(8, 600)]);
    }

    /// A clip of Counter-Strike 2 with `markers` as `(kind, second)`.
    fn cs2(mode: &str, markers: &[(&str, i64)]) -> Sidecar {
        let kind = |id: &str, counts_as: &[&str]| {
            serde_json::json!({
                "id": id, "one": id, "many": id, "title": id, "mark": "diamond", "weight": 1,
                "counts_as": counts_as
            })
        };
        let markers = markers.iter().map(|(kind, at)| {
            serde_json::json!({
                "kind": kind, "at": at * 10_000_000, "source": "game_api", "confidence": 100
            })
        });
        serde_json::from_value(serde_json::json!({
            "version": 7,
            "id": format!("{:032x}", 1),
            "game": "cs2",
            "game_name": "Counter-Strike 2",
            "kind": "auto",
            "created": 0,
            "duration": 100 * 10_000_000,
            "video": {
                "codec": "av1", "width": 320, "height": 180, "bitrate": 1_000_000, "hdr": false,
                "frame_rate": { "num": 30, "den": 1 }
            },
            "kinds": [
                kind("kill", &[]),
                kind("headshot", &["kill"]),
                kind("one_tap", &["headshot", "kill"]),
                kind("death", &[]),
                kind("round_win", &[])
            ],
            "markers": markers.collect::<Vec<_>>(),
            "facets": [{ "kind": "mode", "value": mode }]
        }))
        .unwrap()
    }

    #[test]
    fn a_round_is_one_run_however_long_it_takes() {
        let mut clip = cs2(
            "Competitive and Premier",
            &[("kill", 5), ("headshot", 40), ("one_tap", 70), ("round_win", 70), ("kill", 90)],
        );
        assert_eq!(said(&of_clip(&clip)), [(70, "3K")], "a single kill keeps its own word");
        clip.markers.retain(|marker| marker.kind != "round_win");
        assert_eq!(said(&of_clip(&clip)), [(90, "4K")]);
        let state = RoundState::Playing;
        clip.rounds = vec![RoundMark { at: TimeSpan::from_secs(60), state }];
        assert_eq!(said(&of_clip(&clip)), [(40, "2K"), (90, "2K")], "a lost round ends it too");
    }

    #[test]
    fn without_rounds_a_run_is_of_one_life_and_close_together() {
        let clip = cs2(
            "Deathmatch",
            &[("kill", 1), ("kill", 9), ("death", 12), ("kill", 14), ("kill", 25), ("kill", 26)],
        );
        assert_eq!(said(&of_clip(&clip)), [(9, "2K"), (26, "2K")]);
        let kills: Vec<(&str, i64)> = (0..7).map(|at| ("headshot", at)).collect();
        assert_eq!(said(&of_clip(&cs2("Deathmatch", &kills))), [(6, "Ace")], "five or more");
    }

    #[test]
    fn another_game_has_no_such_names() {
        let mut clip = cs2("Deathmatch", &[("kill", 1), ("kill", 2)]);
        clip.game = GameId::new("rust");
        assert_eq!(of_clip(&clip), []);
    }
}
