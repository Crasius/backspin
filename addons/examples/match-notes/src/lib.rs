//! Notes to a match, at the time they are about. It has no page of its own: a field for them stands
//! in the match on the page of `match-timeline`, and what was written goes on the timeline there. So
//! it needs that add-on, and says so: without it, it rests, and the user reads why.

use backspin::prelude::*;
use match_marks::{Happened, MatchId, MatchMarks};

#[derive(Default)]
pub struct MatchNotes {
    /// The notes to each match, by its number.
    notes: SavedMap<Vec<Happened>>,
    /// The minute the next one is about.
    minute: State<f64>,
}

impl Addon for MatchNotes {
    fn setup(app: &mut Setup<Self>) {
        app.needs("match-timeline", "0.1", t!("needs_timeline"));
        app.beside("match-timeline/match", Self::write).title(t!("notes"));
        app.gives::<MatchMarks>(Self::marks);
    }
}

impl MatchNotes {
    fn write(&self, match_id: MatchId) -> View {
        row((
            number(&self.minute, 0.0..=60.0).unit(t!("minutes")).named(t!("minute")),
            text_field("").placeholder(t!("new")).on_submit(Self::add_note.with(match_id)).grow(),
        ))
    }

    #[expect(clippy::cast_possible_truncation, reason = "the field takes an hour at most")]
    fn add_note(&self, match_id: MatchId, words: String) {
        if words.trim().is_empty() {
            return;
        }
        let minute = mins(self.minute.get() as i64);
        let note = Happened { at: minute, icon: Icon::PENCIL_SIMPLE, says: words };
        self.notes.update(match_id.0.to_string(), |notes| notes.push(note));
    }

    fn marks(&self, match_id: MatchId) -> Vec<Happened> {
        self.notes.get(match_id.0.to_string()).unwrap_or_default()
    }
}

backspin::export!(MatchNotes);

#[cfg(test)]
mod tests {
    use backspin::contract::view::{On, Value};
    use backspin::test::TestApp;
    use match_timeline::MatchTimeline;

    use super::*;

    const PLACE: &str = "match-timeline/match";

    #[test]
    fn a_note_is_on_the_timeline_of_its_match_and_of_no_other() {
        let mut timeline = TestApp::<MatchTimeline>::named("match-timeline");
        let mut notes = timeline.neighbour::<MatchNotes>("match-notes");
        timeline.page("matches");
        timeline.meet(&mut notes);
        assert!(!timeline.page("matches").sees("match-notes"));

        notes.addon(|addon| addon.minute.set(4.0));
        let words = Value::Text("Too greedy".into());
        notes.beside(PLACE, &MatchId(7)).change(On::Submit, words).shot("a note");
        assert_eq!(notes.gives::<MatchMarks>(&MatchId(7))[0].at, mins(4));
        assert_eq!(notes.gives::<MatchMarks>(&MatchId(6)), []);
        timeline.meet(&mut notes);
        // On the timeline it is an icon, with these words as its hint.
        timeline.page("matches").node("4:00 Too greedy");
        notes.assert_no_failure();
        timeline.assert_no_failure();
    }
}
