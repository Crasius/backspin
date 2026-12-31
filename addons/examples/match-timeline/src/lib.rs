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
        scroll(MATCHES.iter().map(|this_match| self.match_card(this_match))).pad(16.0)
    }

    fn match_card(&self, this_match: &Match) -> View {
        let kills: Vec<Happened> = this_match.kills.iter().map(|second| kill(*second)).collect();
        let mut lanes = vec![self.lane(this_match, t!("kills"), Some(&kills))];
        for gift in gifts::<MatchMarks>(&this_match.id) {
            let marks = gift.value().map(Vec::as_slice);
            lanes.push(self.lane(this_match, gift.addon(), marks));
        }
        card((
            heading(this_match.title),
            column(lanes),
            region("match").about(&this_match.id).arrange(Arrange::Tabs),
        ))
    }

    /// What one add-on knows of the match. `marks` is `None` while they are still on their way.
    fn lane(&self, this_match: &Match, addon: &str, marks: Option<&[Happened]>) -> Option<View> {
        let line = match marks {
            // An add-on that has nothing on this match takes no room.
            Some([]) => return None,
            Some(marks) => kit::track(marks.iter().map(|mark| {
                let hint = format!("{} {}", mark.at, mark.says);
                let mark_icon = icon(mark.icon.clone()).size(18.0).hint(hint);
                (share_of(mark.at, this_match.length), mark_icon)
            })),
            None => row(small(t!("on_its_way")).muted()).height(28.0),
        };
        Some(row((label(addon).width(120.0), line.grow())))
    }
}

fn kill(second: i64) -> Happened {
    Happened { at: secs(second), icon: Icon::CROSSHAIR, says: t!("kill").to_owned() }
}

/// How far along `length` a moment is, from 0 to 1.
#[expect(clippy::cast_possible_truncation, reason = "a share of the line")]
fn share_of(moment: Span, length: Span) -> f32 {
    (moment.secs() / length.secs()) as f32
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
