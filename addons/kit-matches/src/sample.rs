//! Invented matches for a demo library: the add-on plays them through in a test's app, so what
//! comes out is what it would have made of real ones.

use backspin::clips::Fact;
use backspin::contract::{Blob, encode};
use backspin::prelude::*;
use backspin::test::TestApp;

use crate::known::{Detail, InMatch, Kda, Kill, Match, Outcome, Part};
use crate::{MatchGame, Matches};

/// A clip of an invented match.
#[derive(Clone, Debug, Default)]
pub struct Cut {
    /// Where in the match it begins.
    pub from: Span,
    pub length: Span,
    pub origin: Origin,
    pub is_favourite: bool,
    /// Moments beside the kills of the match, by their kind and place in the clip.
    pub moments: Vec<(&'static str, Span)>,
}

/// Plays a match in `app` and saves its clips; the kills of `detail` that fall into one become
/// its moments. What the game says grows with the match, as a real one's does.
pub fn play<G: MatchGame>(app: &mut TestApp<G>, of: &Match, detail: &Detail, cuts: &[Cut]) {
    app.now(of.started + secs(1));
    app.game_starts(G::GAME);
    let say = |app: &mut TestApp<G>, at: Span, outcome: Outcome| {
        app.now(of.started + at);
        let kills: Vec<Kill> =
            detail.kills.iter().filter(|kill| kill.clock <= at).cloned().collect();
        let part = |own: u32| part_of(own, at, of.length);
        // As many as the kills say by then, and the rest over the whole match.
        let told = |part: Part| {
            u32::try_from(kills.iter().filter(|kill| kill.part == part).count()).unwrap_or(0)
        };
        let kda = Kda {
            kills: part(of.kda.kills).max(told(Part::Kill)),
            deaths: part(of.kda.deaths).max(told(Part::Death)),
            assists: part(of.kda.assists).max(told(Part::Assist)),
        };
        let rounds = of.rounds.map(|(won, lost)| (part(won), part(lost)));
        let seen = Match { length: at, outcome, kda, rounds, ..of.clone() };
        let detail = Detail { kills, teams: detail.teams.clone() };
        app.addon(|_| Matches::<G>::own().now(seen, detail));
    };
    let mut said = secs(1);
    say(app, said, Outcome::Running);
    // A game says something all the time; every five minutes is enough to be believed.
    let mut say_until = |app: &mut TestApp<G>, to: Span| {
        while said + mins(5) < to {
            said = said + mins(5);
            say(app, said, Outcome::Running);
        }
        said = said.max(to);
    };
    for cut in cuts {
        let to = cut.from + cut.length;
        say_until(app, to);
        say(app, to, Outcome::Running);
        let mut moments: Vec<Moment> = detail
            .kills
            .iter()
            .filter(|kill| (cut.from..=to).contains(&kill.clock))
            .map(|kill| moment(kill.part.moment(), kill.clock - cut.from))
            .chain(cut.moments.iter().map(|(kind, at)| moment(kind, *at)))
            .collect();
        moments.sort_by_key(|moment| moment.at);
        app.saves_clip(Clip {
            created: of.started + cut.from,
            length: cut.length,
            origin: cut.origin,
            favourite: cut.is_favourite,
            moments,
            // About 50 Mbit/s.
            bytes: cut.length.millis().unsigned_abs() * 6_250,
            ..backspin::test::clip(G::GAME)
        });
    }
    say_until(app, of.length);
    say(app, of.length, if of.outcome.is_told() { of.outcome } else { Outcome::Running });
    app.game_ends(G::GAME);
}

/// `clip` as the add-on of its game leaves it in the library: a clip of the match `of`. For the
/// tests of an add-on that only reads matches.
pub fn in_match(clip: Clip, of: &Match) -> Clip {
    let fact = InMatch { of: of.clone(), ..InMatch::default() };
    let mut facts = clip.facts;
    facts.insert(format!("{}/{}", clip.game, InMatch::NAME), Blob(encode(&fact)));
    Clip { facts, ..clip }
}

/// How much of `whole` there is after `at` of `length`.
fn part_of(whole: u32, at: Span, length: Span) -> u32 {
    let done = i64::from(whole) * at.millis() / length.millis().max(1);
    u32::try_from(done).unwrap_or(0).min(whole)
}

fn moment(kind: &str, at: Span) -> Moment {
    let label = match kind {
        "kill" => "Kill",
        "headshot" => "Headshot",
        "one_tap" => "One-tap",
        "death" => "Death",
        "assist" => "Assist",
        "round_win" => "Round won",
        "match_win" => "Match won",
        other => other,
    };
    let weight = match kind {
        "death" => 0,
        "assist" => 6,
        _ => 40,
    };
    Moment { kind: kind.to_owned(), label: label.to_owned(), at, weight, ..Moment::default() }
}
