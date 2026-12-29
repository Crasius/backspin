//! Clips of games that have no add-on with invented matches of its own: two weeks of somebody who
//! plays a bit of everything.

use backspin::test::clip;
use backspin_contract::clip::{Clip, Moment, Origin, Time, mins, secs};

/// The name people know a game by.
pub(crate) fn name_of(game: &str) -> &str {
    match game {
        "cs2" => "Counter-Strike 2",
        "league-of-legends" => "League of Legends",
        "the-finals" => "THE FINALS",
        "valorant" => "VALORANT",
        "overwatch" => "Overwatch",
        "kovaaks" => "KovaaK's",
        other => other,
    }
}

/// A clip in short.
struct Own {
    game: &'static str,
    minutes_ago: i64,
    seconds: i64,
    /// Its kinds of moments and the second each is at.
    moments: &'static [(&'static str, i64)],
    title: &'static str,
    tags: &'static [&'static str],
    is_favourite: bool,
    /// Something of the game's session: its name and value.
    session: Option<(&'static str, &'static str)>,
}

const NONE: Own = Own {
    game: "",
    minutes_ago: 0,
    seconds: 0,
    moments: &[],
    title: "",
    tags: &[],
    is_favourite: false,
    session: None,
};

const HOUR: i64 = 60;
const DAY: i64 = 24 * HOUR;

const CLIPS: &[Own] = &[
    Own {
        game: "the-finals",
        minutes_ago: 3 * HOUR,
        seconds: 18,
        moments: &[("kill", 6), ("kill", 9), ("kill", 13)],
        tags: &["squad"],
        is_favourite: true,
        ..NONE
    },
    Own {
        game: "the-finals",
        minutes_ago: 3 * HOUR + 14,
        seconds: 14,
        moments: &[("kill", 8), ("assist", 11)],
        ..NONE
    },
    Own {
        game: "the-finals",
        minutes_ago: 3 * HOUR + 39,
        seconds: 21,
        moments: &[("kill", 7), ("kill", 16)],
        title: "Stole the cashout through the roof",
        tags: &["funny", "squad"],
        ..NONE
    },
    Own {
        game: "valorant",
        minutes_ago: DAY + 2 * HOUR,
        seconds: 22,
        moments: &[("kill", 5), ("kill", 9), ("kill", 12), ("kill", 17)],
        is_favourite: true,
        session: Some(("map", "Ascent")),
        ..NONE
    },
    Own {
        game: "valorant",
        minutes_ago: DAY + 2 * HOUR + 25,
        seconds: 15,
        moments: &[("kill", 9)],
        session: Some(("map", "Ascent")),
        ..NONE
    },
    Own {
        game: "valorant",
        minutes_ago: DAY + 3 * HOUR + 10,
        seconds: 17,
        moments: &[("kill", 6), ("kill", 12)],
        title: "Through the smoke",
        tags: &["lucky"],
        session: Some(("map", "Haven")),
        ..NONE
    },
    Own {
        game: "kovaaks",
        minutes_ago: 2 * DAY + HOUR,
        seconds: 30,
        moments: &[("highscore", 27)],
        title: "VT Pasu Advanced S5: 1021",
        tags: &["aim"],
        session: Some(("scenario", "VT Pasu Advanced S5")),
        ..NONE
    },
    Own {
        game: "kovaaks",
        minutes_ago: 2 * DAY + HOUR + 12,
        seconds: 30,
        moments: &[("highscore", 27)],
        title: "VT FlyTS Advanced S5: 2764",
        tags: &["aim"],
        session: Some(("scenario", "VT FlyTS Advanced S5")),
        ..NONE
    },
    Own {
        game: "overwatch",
        minutes_ago: 5 * DAY + 4 * HOUR,
        seconds: 16,
        moments: &[("kill", 7), ("kill", 10)],
        ..NONE
    },
    Own {
        game: "overwatch",
        minutes_ago: 5 * DAY + 4 * HOUR + 31,
        seconds: 13,
        moments: &[("kill", 6), ("assist", 9)],
        title: "Boop off the bridge",
        tags: &["funny"],
        ..NONE
    },
    Own {
        game: "the-finals",
        minutes_ago: 9 * DAY + 2 * HOUR,
        seconds: 19,
        moments: &[("kill", 8), ("kill", 14)],
        ..NONE
    },
];

pub(crate) fn clips(now: Time) -> Vec<Clip> {
    let clips = CLIPS.iter().map(|own| Clip {
        created: now - mins(own.minutes_ago),
        length: secs(own.seconds),
        title: own.title.to_owned(),
        favourite: own.is_favourite,
        origin: if own.title.is_empty() { Origin::Auto } else { Origin::Hotkey },
        tags: own.tags.iter().map(|&tag| tag.to_owned()).collect(),
        session: own
            .session
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        moments: own.moments.iter().map(|&(kind, at)| moment(kind, at)).collect(),
        ..clip(own.game)
    });
    clips.collect()
}

fn moment(kind: &str, at: i64) -> Moment {
    Moment { kind: kind.to_owned(), at: secs(at), ..Moment::default() }
}
