//! A page of matches, each with its timeline. The kills are its own. What else happened other
//! add-ons say, as values of a type both know ([`MatchMarks`]), and it draws them on the same line
//! of time. What they want to show of a match stands below, a tab for each.

use backspin::prelude::*;
use match_marks::{Happened, MatchId, MatchMarks};

/// A match as the service of a game would tell it.
struct Match {
    id: MatchId,
    title: &'static str,
    length: Span,
    kills: &'static [i64],
}

const MATCHES: [Match; 2] = [
    Match {
        id: MatchId(7),
        title: "Ahri, 12 / 3 / 9",
        length: mins(31),
        kills: &[190, 402, 415, 903, 1260, 1755],
    },
    Match { id: MatchId(6), title: "Lux, 4 / 6 / 14", length: mins(24), kills: &[540, 1101] },
];

#[derive(Default)]
pub struct MatchTimeline;

impl Addon for MatchTimeline {
    fn setup(app: &mut Setup<Self>) {
        app.page("matches", t!("matches"), Self::matches).icon(Icon::TROPHY);
        app.opens("match");
    }
}

impl MatchTimeline {
    fn matches(&self) -> View {
        scroll(MATCHES.iter().map(|own| self.one(own))).pad(16.0)
    }

    fn one(&self, own: &Match) -> View {
        let kill = |at: &i64| Happened {
            at: secs(*at),
            icon: Icon::CROSSHAIR,
            says: t!("kill").to_owned(),
        };
        let kills: Vec<_> = own.kills.iter().map(kill).collect();
        let others = gifts::<MatchMarks>(&own.id).into_iter();
        card((
            heading(own.title),
            self.lane(own, t!("kills"), Some(&kills)),
            column(
                others.map(|gift| self.lane(own, gift.addon(), gift.value().map(Vec::as_slice))),
            ),
            region("match").about(&own.id).arrange(Arrange::Tabs),
        ))
    }

    /// What one of them knows of the match; `None` while that is still on its way.
    fn lane(&self, own: &Match, from: &str, marks: Option<&[Happened]>) -> Option<View> {
        #[expect(clippy::cast_possible_truncation, reason = "a share of the line")]
        let along = |at: Span| (at.secs() / own.length.secs()) as f32;
        let line = match marks {
            // Who has nothing on this match takes no room.
            Some([]) => return None,
            Some(marks) => kit::track(marks.iter().map(|mark| {
                let says = format!("{} {}", mark.at, mark.says);
                (along(mark.at), icon(mark.icon.clone()).size(18.0).hint(says))
            })),
            None => column(small(t!("on_its_way")).muted()).height(28.0),
        };
        Some(row((label(from).width(120.0), line.grow())))
    }
}

backspin::export!(MatchTimeline);

#[cfg(test)]
mod tests {
    use backspin::test::TestApp;

    use super::*;

    #[test]
    fn what_others_know_of_a_match_stands_on_its_timeline() {
        let mut app = TestApp::<MatchTimeline>::named("match-timeline");
        let boots = Happened { at: secs(62), icon: Icon::STAR, says: "Boots".to_owned() };
        app.has_gifts::<MatchMarks>(
            &MatchId(7),
            [("Build tips", Some(vec![boots])), ("Notes", None), ("Replays", Some(Vec::new()))],
        );
        let page = app.page("matches");
        assert!(page.sees("Build tips"));
        // The words of an icon stand in its hint.
        page.node("1:02 Boots");
        assert!(page.sees("Notes") && page.sees("On its way"));
        assert!(!page.sees("Replays"), "it knows nothing of this match");
        page.shot("timeline");
        app.assert_no_failure();
    }
}
