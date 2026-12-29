//! Invented matches for a demo library and the tests.

use backspin::prelude::*;
use backspin::test::{Sample, TestApp};
use kit_matches::sample::{Cut, play};
use kit_matches::{Detail, Kda, Match, MatchGame, Outcome, Thing};

use crate::{Cs2, called};

type Moments = &'static [(&'static str, i64)];

/// The map, the mode, how many minutes ago it ended, its minutes, the rounds, the score, and its
/// clips: the minute each begins at, its seconds, and what happens in it.
type Played = (
    &'static str,
    &'static str,
    i64,
    i64,
    Option<(u32, u32)>,
    [u32; 3],
    &'static [(i64, i64, Moments)],
);

const DAY: i64 = 24 * 60;

const PLAYED: [Played; 8] = [
    (
        "de_dust2",
        "Competitive",
        25,
        41,
        Some((13, 8)),
        [24, 15, 6],
        &[
            (4, 21, &[("headshot", 9), ("kill", 13), ("round_win", 17)]),
            (
                17,
                34,
                &[
                    ("one_tap", 10),
                    ("headshot", 15),
                    ("kill", 19),
                    ("headshot", 24),
                    ("kill", 28),
                    ("round_win", 29),
                ],
            ),
            (40, 26, &[("kill", 10), ("headshot", 16), ("match_win", 21)]),
        ],
    ),
    (
        "de_mirage",
        "Competitive",
        75,
        47,
        Some((11, 13)),
        [19, 20, 4],
        &[
            (12, 24, &[("headshot", 10), ("headshot", 14), ("death", 20)]),
            (33, 28, &[("kill", 11), ("kill", 16), ("headshot", 22)]),
        ],
    ),
    (
        "de_nuke",
        "Competitive",
        DAY + 40,
        55,
        Some((15, 15)),
        [27, 22, 5],
        &[
            (22, 30, &[("one_tap", 12), ("kill", 18), ("headshot", 23), ("kill", 26)]),
            (54, 22, &[("headshot", 12), ("round_win", 16)]),
        ],
    ),
    (
        "de_vertigo",
        "Wingman",
        DAY + 105,
        16,
        Some((9, 3)),
        [15, 7, 3],
        &[(6, 19, &[("headshot", 9), ("kill", 12), ("round_win", 13)])],
    ),
    (
        "de_inferno",
        "Deathmatch",
        4 * DAY + 30,
        10,
        None,
        [38, 26, 9],
        &[
            (2, 25, &[("headshot", 8), ("one_tap", 11), ("kill", 17), ("headshot", 20)]),
            (7, 18, &[("one_tap", 10)]),
        ],
    ),
    (
        "de_ancient",
        "Competitive",
        4 * DAY + 45,
        33,
        Some((13, 4)),
        [21, 9, 8],
        &[(15, 27, &[("kill", 9), ("headshot", 15), ("kill", 21), ("round_win", 22)])],
    ),
    (
        "cs_office",
        "Casual",
        8 * DAY + 60,
        22,
        Some((6, 8)),
        [12, 11, 2],
        &[(9, 20, &[("kill", 9), ("kill", 14)])],
    ),
    (
        "de_anubis",
        "Competitive",
        13 * DAY + 15,
        38,
        Some((13, 9)),
        [18, 14, 7],
        &[(30, 32, &[("headshot", 10), ("kill", 17), ("headshot", 25), ("round_win", 27)])],
    ),
];

/// The library of somebody who played until shortly before `now`.
pub fn sample(now: Time) -> Sample {
    let mut app = TestApp::<Cs2>::named(Cs2::GAME);
    // The oldest first, as they were played.
    for (map, mode, minutes_ago, minutes, rounds, [kills, deaths, assists], clips) in
        PLAYED.into_iter().rev()
    {
        let outcome = match rounds {
            None => Outcome::Unknown,
            Some((won, lost)) if won > lost => Outcome::Won,
            Some((won, lost)) if won < lost => Outcome::Lost,
            Some(_) => Outcome::Draw,
        };
        let of = Match {
            who: Thing::new(format!("map-{map}"), called(map)),
            mode: mode.to_owned(),
            started: now - mins(minutes_ago + minutes),
            length: mins(minutes),
            outcome,
            kda: Kda::new(kills, deaths, assists),
            rounds,
            ..Match::default()
        };
        let cuts: Vec<Cut> = clips
            .iter()
            .map(|(minute, length, moments)| Cut {
                from: mins(*minute),
                length: secs(*length),
                origin: Origin::Auto,
                is_favourite: moments.len() > 5,
                moments: moments.iter().map(|(kind, at)| (*kind, secs(*at))).collect(),
            })
            .collect();
        play(&mut app, &of, &Detail::default(), &cuts);
    }
    app.sample()
}
