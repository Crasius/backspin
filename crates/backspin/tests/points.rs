//! A place that takes values: who gives, who reads, and the two together. Neither knows the other;
//! both know the point.

#![expect(
    clippy::unused_self,
    clippy::needless_pass_by_value,
    reason = "handlers and views are methods that take what they are handed, as in any add-on"
)]

use backspin::Memo;
use backspin::prelude::*;
use backspin::test::{Op, TestApp};

#[data]
struct MatchId(u64);

/// Something that happened, at a second of the match.
#[data]
struct Mark {
    at: u32,
    says: String,
}

/// What others know of a match, for its timeline.
#[point("league-of-legends.match-marks/1")]
type MatchMarks = fn(MatchId) -> Vec<Mark>;

/// The gold at a second of the match.
#[point("league-of-legends.match-gold/1")]
type MatchGold = fn(MatchId) -> Vec<u32>;

fn mark(at: u32, says: &str) -> Mark {
    Mark { at, says: says.to_owned() }
}

#[derive(Default)]
struct League {
    of: State<u64>,
    picked: State<usize>,
    count: Memo<usize>,
}

impl Addon for League {
    fn setup(app: &mut Setup<Self>) {
        app.page("timeline", "Timeline", Self::timeline);
        app.page("count", "Count", Self::counted);
        app.clip_menu("Count the marks", Self::count);
    }
}

impl League {
    fn timeline(&self) -> View {
        if self.of.get() == 0 {
            return text("No match yet");
        }
        let line = |gift: Gift<Vec<Mark>>| match gift.value() {
            None => text(format!("{} ..", gift.addon())),
            Some(marks) => column(marks.iter().map(|own| text(format!("{} {}", own.at, own.says)))),
        };
        let count = button("Count").on_click(Self::pick);
        column((count, column(gifts::<MatchMarks>(&MatchId(self.of.get())).into_iter().map(line))))
    }

    fn all(&self) -> usize {
        let all = gifts::<MatchMarks>(&MatchId(self.of.get()));
        all.iter().filter_map(Gift::value).map(Vec::len).sum()
    }

    fn pick(&self) {
        self.picked.set(self.all());
    }

    fn count(&self, _: Clip) {
        self.pick();
    }

    fn counted(&self) -> View {
        number_of(*self.count.get(|| self.all()))
    }
}

fn number_of(count: usize) -> View {
    text(format!("{count} marks"))
}

fn is_read(app: &TestApp<League>) -> bool {
    app.holds(|op| matches!(op, Op::Point { .. }))
}

fn league() -> TestApp<League> {
    let mut app = TestApp::<League>::named("league-of-legends");
    app.addon(|own| own.of.set(7));
    app
}

#[test]
fn a_view_reads_a_point_and_is_drawn_again_with_every_answer() {
    let mut app = league();
    assert_eq!(app.page("timeline").tree().words(), ["Count"], "nobody gives anything");
    app.has_gifts::<MatchMarks>(&MatchId(7), [("Build tips", None), ("Notes", None)]);
    assert_eq!(app.page("timeline").tree().words(), ["Count", "Build tips ..", "Notes .."]);

    let marks = vec![mark(62, "Boots"), mark(300, "Sword")];
    app.has_gifts::<MatchMarks>(&MatchId(7), [("Build tips", None), ("Notes", Some(marks))]);
    let words = ["Count", "Build tips ..", "62 Boots", "300 Sword"];
    assert_eq!(app.page("timeline").tree().words(), words, "nobody waits for anybody");

    app.has_gifts::<MatchMarks>(&MatchId(8), [("Notes", Some(vec![mark(1, "Another match")]))]);
    assert_eq!(app.page("timeline").tree().words(), words);
    app.addon(|own| own.of.set(8));
    assert_eq!(app.page("timeline").tree().words(), ["Count", "1 Another match"]);
}

#[test]
fn a_reading_ends_with_the_last_view_that_reads_it() {
    let mut app = league();
    app.page("timeline");
    assert!(is_read(&app));
    app.addon(|own| own.of.set(0));
    app.page("timeline");
    assert!(!is_read(&app), "it is on the screen and reads no point any more");
}

#[test]
fn a_handler_has_what_the_view_has() {
    let mut app = league();
    app.has_gifts::<MatchMarks>(&MatchId(7), [("Notes", Some(vec![mark(1, "Ward")]))]);
    app.page("timeline").click("Count");
    assert_eq!(app.addon(|own| own.picked.get()), 1);
}

#[test]
fn a_memo_reads_no_point() {
    let mut app = league();
    app.has_gifts::<MatchMarks>(&MatchId(7), [("Notes", Some(vec![mark(1, "Ward")]))]);
    assert!(app.page("count").sees("0 marks"));
    assert!(!is_read(&app), "it would be read for as long as the memo holds");
    let said = app.logged();
    assert!(said.iter().any(|(_, line)| line.contains("never in a `Memo`")), "{said:?}");
}

#[test]
fn what_is_something_else_is_left_out_with_a_line_for_the_author() {
    /// The same name, from a crate that is older.
    #[point("league-of-legends.match-marks/1")]
    type Older = fn(MatchId) -> Vec<u32>;

    // The host leaves out who was built for other types; two that are written the same get this far.
    let mut app = league();
    app.page("timeline");
    app.has_gifts::<Older>(&MatchId(7), [("Notes", Some(vec![1]))]);
    assert_eq!(app.page("timeline").tree().words(), ["Count"], "another shape is another point");
}

#[derive(Default)]
struct Tips {
    boots: State<Option<u32>>,
}

impl Addon for Tips {
    fn setup(app: &mut Setup<Self>) {
        app.gives::<MatchMarks>(Self::marks);
        app.clip_menu("Mark the gold", Self::nothing);
    }
}

impl Tips {
    fn marks(&self, id: MatchId) -> Vec<Mark> {
        let gold = gifts::<MatchGold>(&id);
        let rich = gold.iter().filter_map(Gift::value).flatten().filter(|own| **own > 1000);
        let rich = rich.map(|own| mark(*own, "Rich"));
        let boots = self.boots.get().map(|at| mark(at, "Boots"));
        boots.into_iter().chain(rich).collect()
    }

    fn nothing(&self, _: Clip) {}
}

#[test]
fn who_gives_says_it_in_a_method_with_the_types_of_the_point() {
    let mut app = TestApp::<Tips>::named("build-tips");
    assert_eq!(app.gives::<MatchMarks>(&MatchId(7)), []);
    app.addon(|own| own.boots.set(Some(62)));
    assert_eq!(app.gives::<MatchMarks>(&MatchId(7)), [mark(62, "Boots")]);
    let place = &app.setup().contributions[0];
    assert_eq!(place.id, "point-league-of-legends-match-marks-marks", "without the version");
}

#[test]
fn who_gives_can_read_another_point_and_says_for_what() {
    let mut app = TestApp::<Tips>::named("build-tips");
    app.has_gifts::<MatchGold>(&MatchId(7), [("Gold", Some(vec![900, 1200]))]);
    assert_eq!(app.gives::<MatchMarks>(&MatchId(7)), [mark(1200, "Rich")]);
    let within = app.did().iter().find_map(|op| match op {
        Op::Point { within, about, .. } => Some((within.clone()?, about.clone())),
        _ => None,
    });
    let (within, about) = within.expect("so that nobody reads in a circle");
    assert_eq!(within.point, "league-of-legends.match-marks/1");
    assert_eq!(within.about, about, "the same match on both sides");
}

#[test]
fn two_add_ons_that_know_the_point_meet_there() {
    let mut league = league();
    let mut tips = league.neighbour::<Tips>("build-tips");
    tips.addon(|own| own.boots.set(Some(62)));
    league.page("timeline");
    league.meet(&mut tips);
    assert!(league.page("timeline").sees("62 Boots"));

    tips.addon(|own| own.boots.set(Some(90)));
    league.meet(&mut tips);
    assert!(league.page("timeline").sees("90 Boots") && !league.page("timeline").sees("62 Boots"));
    league.loses(tips);
    assert_eq!(league.page("timeline").tree().words(), ["Count"]);
}
