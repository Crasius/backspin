//! What is still there when the user comes back to a place: all that a component remembers which
//! `setup` names, nothing of what one in a view does.

use backspin::contract::place::Place;
use backspin::prelude::*;
use backspin::test::{TestApp, clip};

/// A page: the month the user looks at and the words they are writing.
#[component]
struct Calendar {
    /// Who plays in it, which the add-on knows.
    player: String,
    month: State<u32>,
    new_entry: State<String>,
    seconds_shown: State<u32>,
}

impl Component for Calendar {
    fn view(&self) -> View {
        column((
            text(format!("{}, month {}", self.player, self.month.get())),
            text(format!("Shown for {} s", self.seconds_shown.get())),
            button("Next").on_click(Self::next),
            field(&self.new_entry).hint("New entry"),
            Entry::new(),
        ))
    }

    async fn run(&self) -> Result {
        loop {
            app::sleep(secs(1)).await?;
            self.seconds_shown.update(|seconds| *seconds += 1);
        }
    }
}

impl Calendar {
    fn next(&self) {
        self.month.update(|month| *month += 1);
    }
}

/// A part of the page.
#[component]
struct Entry {
    is_open: State<bool>,
}

impl Component for Entry {
    fn view(&self) -> View {
        let words = if self.is_open.get() { "Fold" } else { "Unfold" };
        button(words).on_click(Self::flip)
    }
}

impl Entry {
    fn flip(&self) {
        self.is_open.update(|is_open| *is_open = !*is_open);
    }
}

/// What the user writes about a clip.
#[component]
struct Draft {
    clip: Clip,
    words: State<String>,
}

impl Component for Draft {
    fn view(&self) -> View {
        column((text(&self.clip.title), field(&self.words).hint("Your words")))
    }
}

struct League {
    player: State<String>,
}

impl Default for League {
    fn default() -> Self {
        Self { player: State::new("Ana".into()) }
    }
}

impl Addon for League {
    fn setup(app: &mut Setup<Self>) {
        app.page("calendar", "Calendar", Self::calendar);
        app.page("entry", "Entry", Entry::new);
        app.page("around", "Around", Self::entry_in_a_view);
        app.settings_page("Entry", Entry::new);
        app.player_panel("Draft", Draft::new);
    }
}

impl League {
    fn calendar(&self) -> Calendar {
        Calendar::new(self.player.get())
    }

    fn entry_in_a_view(&self) -> View {
        column((text(self.player.get()), Entry::new()))
    }
}

fn app() -> TestApp<League> {
    TestApp::new()
}

#[test]
fn a_page_remembers_what_the_user_did_when_they_come_back() {
    let mut app = app();
    app.page("calendar").click("Next").types("Finals");
    app.leaves(&Place::Page);
    app.addon(|league| league.player.set("Ben".into()));
    let page = app.page("calendar");
    assert!(page.sees("Ben, month 1"), "its input is the one of now: {}", page.text());
    assert!(page.sees("Finals"), "{}", page.text());
}

#[test]
fn what_a_page_does_goes_on_only_while_it_is_shown() {
    let mut app = app();
    app.page("calendar").outside(|app| app.passes(secs(2)));
    app.leaves(&Place::Page);
    assert!(!app.holds(|_| true), "nothing of it is on its way");
    app.passes(secs(5));
    let mut page = app.page("calendar");
    assert!(page.sees("Shown for 2 s"), "{}", page.text());
    page.outside(|app| app.passes(secs(1)));
    assert!(page.sees("Shown for 3 s"), "it began anew, once: {}", page.text());
}

#[test]
fn a_part_of_a_view_begins_anew_with_it() {
    let mut app = app();
    app.page("entry").click("Unfold");
    app.page("around").click("Unfold");
    app.page("calendar").click("Next").click("Unfold");
    app.leaves(&Place::Page);
    app.page("entry").node("Fold");
    app.page("around").node("Unfold");
    app.page("calendar").node("Unfold");
}

#[test]
fn each_place_has_one_of_its_own() {
    let mut app = app();
    app.page("entry").click("Unfold");
    app.leaves(&Place::Page);
    app.settings_page("Entry").click("Unfold").click("Fold");
    app.leaves(&Place::Settings);
    app.page("entry").node("Fold");
    app.settings_page("Entry").node("Unfold");
}

#[test]
fn a_panel_remembers_what_belongs_to_the_clip_that_was_open_last() {
    let mut app = app();
    let ace = app.clip(Clip { title: "Ace".into(), ..clip("lol") });
    let steal = app.clip(Clip { title: "Steal".into(), ..clip("lol") });
    app.player_panel(ace).types("Watch the map");
    app.leaves(&Place::PlayerPanel);
    assert!(app.player_panel(ace).sees("Watch the map"));
    app.leaves(&Place::PlayerPanel);

    assert!(!app.player_panel(steal).sees("Watch the map"));
    app.leaves(&Place::PlayerPanel);
    assert!(!app.player_panel(ace).sees("Watch the map"));
}

#[test]
fn it_is_forgotten_when_the_add_on_starts_anew() {
    let mut app = app();
    app.page("calendar").click("Next");
    let mut app = app.started_again();
    assert!(app.page("calendar").sees("Ana, month 0"));
}

/// Regression: a page the user had left held everything it was made of until they came back.
mod what_a_closed_page_holds {
    use std::cell::{Cell, RefCell};
    use std::rc::{Rc, Weak};

    use super::*;

    /// The rounds of a match, which are much to hold.
    #[component]
    struct Timeline {
        rounds: Rc<Vec<u32>>,
        worked: Rc<Cell<u32>>,
        round: State<u32>,
        is_even: Memo<bool>,
    }

    impl Component for Timeline {
        fn view(&self) -> View {
            let is_even = self.is_even.get(|| {
                self.worked.set(self.worked.get() + 1);
                self.round.get().is_multiple_of(2)
            });
            let half = if *is_even { "first" } else { "second" };
            let (round, count) = (self.round.get(), self.rounds.len());
            button(format!("Round {round} of {count}, {half} half")).on_click(Self::next)
        }
    }

    impl Timeline {
        fn next(&self) {
            self.round.update(|round| *round += 1);
        }
    }

    #[derive(Default)]
    struct Match {
        given: RefCell<Weak<Vec<u32>>>,
        worked: Rc<Cell<u32>>,
    }

    impl Addon for Match {
        fn setup(app: &mut Setup<Self>) {
            app.page("rounds", "Rounds", Self::rounds);
        }
    }

    impl Match {
        fn rounds(&self) -> Timeline {
            let rounds = Rc::new(vec![40, 95, 12]);
            self.given.replace(Rc::downgrade(&rounds));
            Timeline::new(rounds, Rc::clone(&self.worked))
        }
    }

    #[test]
    fn is_what_the_user_did_and_nothing_it_was_given_or_worked_out() {
        let mut app = TestApp::<Match>::new();
        app.page("rounds").click("Round 0 of 3, first half");
        assert_eq!(app.addon(|game| game.worked.get()), 2);
        app.leaves(&Place::Page);
        assert!(app.addon(|game| game.given.borrow().upgrade().is_none()));
        assert!(app.page("rounds").sees("Round 1 of 3, second half"));
        assert_eq!(app.addon(|game| game.worked.get()), 3);
    }
}
