//! Invented matches for a demo library: the add-on plays them through in a test's app, so what
//! comes out is what it would have made of real ones.

use backspin::prelude::*;
use backspin::test::TestApp;

use crate::known::{Detail, Kill, Match, Outcome};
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
        let seen = Match { length: at, outcome, ..of.clone() };
        let detail = Detail { kills, teams: detail.teams.clone() };
        app.addon(|_| Matches::<G>::own().now(seen, detail));
    };
    say(app, secs(1), Outcome::Running);
    for cut in cuts {
        let to = cut.from + cut.length;
        say(app, to, Outcome::Running);
        let mut moments: Vec<Moment> = detail
            .kills
            .iter()
            .filter(|kill| (cut.from..=to).contains(&kill.clock))
            .map(|kill| moment(kill.part.moment(), kill.clock - cut.from))
            .chain(cut.moments.iter().map(|(kind, at)| moment(kind, *at)))
            .collect();
        moments.sort_by_key(|moment| moment.at);
        let created = of.started + if cut.origin == Origin::Recording { cut.from } else { to };
        app.saves_clip(Clip {
            created,
            length: cut.length,
            origin: cut.origin,
            favourite: cut.is_favourite,
            moments,
            // About 50 Mbit/s.
            bytes: cut.length.millis().unsigned_abs() * 6_250,
            ..backspin::test::clip(G::GAME)
        });
    }
    if of.outcome.is_told() {
        say(app, of.length, of.outcome);
    }
    app.game_ends(G::GAME);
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
