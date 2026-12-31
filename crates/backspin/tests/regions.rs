//! Two add-ons on one page: one opens a place, the other fills it.

#![expect(
    clippy::unused_self,
    clippy::needless_pass_by_value,
    reason = "handlers and views are methods that take what they are handed, as in any add-on"
)]

use backspin::prelude::*;
use backspin::test::TestApp;

/// How the two agree on a match.
#[data]
struct MatchId(String);

#[derive(Default)]
struct League;

impl Addon for League {
    fn setup(app: &mut Setup<Self>) {
        app.opens("match");
        app.page("match", "Match", Self::own_match);
        app.page("foreign", "Foreign", Self::foreign);
    }
}

impl League {
    fn own_match(&self) -> View {
        column((text("Ahri"), region("match").about(&MatchId("EUW1_7".into()))))
    }

    fn foreign(&self) -> View {
        column((text("Ahri"), region("cs2/match")))
    }
}

#[derive(Default)]
struct Tips;

impl Addon for Tips {
    fn setup(app: &mut Setup<Self>) {
        app.beside("league-of-legends/match", Self::tips);
    }
}

impl Tips {
    fn tips(&self, of: MatchId) -> View {
        text(format!("Tips for {}", of.0))
    }
}

/// Expects a number where the other one says a word.
#[derive(Default)]
struct Wrong;

impl Addon for Wrong {
    fn setup(app: &mut Setup<Self>) {
        app.beside("league-of-legends/match", Self::by_number);
    }
}

impl Wrong {
    fn by_number(&self, number: u64) -> View {
        text(number.to_string())
    }
}

#[derive(Default)]
struct Plain;

impl Addon for Plain {
    fn setup(app: &mut Setup<Self>) {
        app.beside("league-of-legends/match", Self::anywhere);
    }
}

impl Plain {
    fn anywhere(&self) -> View {
        text("Good luck")
    }
}

#[test]
fn who_fills_a_place_knows_what_it_is_about() {
    let mut league = TestApp::<League>::named("league-of-legends");
    assert_eq!(league.setup().regions, ["league-of-legends/match"]);
    let page = league.page("match").tree().clone();

    let mut tips = TestApp::<Tips>::named("build-tips");
    assert!(tips.fills(&page).unwrap().sees("Tips for EUW1_7"));
    let mut plain = TestApp::<Plain>::named("plain");
    assert!(plain.fills(&page).unwrap().sees("Good luck"));
}

#[test]
fn who_cannot_read_it_draws_nothing_and_says_so_once_with_both_names() {
    let mut league = TestApp::<League>::named("league-of-legends");
    let page = league.page("match").tree().clone();
    let mut wrong = TestApp::<Wrong>::named("wrong-tips");
    assert!(wrong.fills(&page).is_none());
    assert!(wrong.fills(&page).is_none());
    let [(_, line)] = wrong.logged() else { panic!("{:?}", wrong.logged()) };
    assert!(line.contains("`league-of-legends`") && line.contains("`wrong-tips`"), "{line}");
}

#[test]
fn nobody_opens_a_place_of_another() {
    let mut league = TestApp::<League>::named("league-of-legends");
    let page = league.page("foreign").tree().clone();
    assert_eq!(page.words(), ["Ahri"]);
    assert!(league.logged()[0].1.contains("is a place of `cs2`"), "{:?}", league.logged());
}
