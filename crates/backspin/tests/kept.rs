//! What is still there when the user comes back to a place: all that a component remembers which
//! `setup` names, nothing of what one in a view does.

use backspin::contract::limits::ANSWERS;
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
        draws: State<u32>,
    }

    impl Addon for Match {
        fn setup(app: &mut Setup<Self>) {
            app.page("rounds", "Rounds", Self::rounds);
        }
    }

    impl Match {
        fn rounds(&self) -> Timeline {
            self.draws.get();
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
        app.addon(|game| game.draws.set(1));
        assert!(app.page("rounds").sees("Round 1 of 3, second half"));
        assert_eq!(app.addon(|game| game.worked.get()), 3, "it is kept again from here on");
    }
}

/// Regression: a component that kept a view it had made was kept by that view in turn, so each one that
/// was ever shown stayed with all it was given.
mod what_a_component_that_is_gone_holds {
    use std::cell::RefCell;
    use std::rc::{Rc, Weak};

    use super::*;

    type Scenes = Vec<u8>;

    /// A card that keeps the small picture it made of its scenes.
    #[component]
    struct Card {
        scenes: Rc<Scenes>,
        preview: Memo<View>,
    }

    impl Component for Card {
        fn view(&self) -> View {
            let preview = self.preview.get(|| Entry::new().into_view());
            column((text(format!("{} scenes", self.scenes.len())), &*preview))
        }
    }

    impl Sheet for Card {}

    /// Makes its preview when somebody asks for it, which takes a while.
    #[component]
    struct SlowCard {
        scenes: Rc<Scenes>,
        preview: Memo<View>,
    }

    impl Component for SlowCard {
        fn view(&self) -> View {
            button("Preview").on_click(Self::open)
        }
    }

    impl SlowCard {
        async fn open(&self) -> Result {
            app::sleep(secs(1)).await?;
            let preview = self.preview.get(|| Entry::new().into_view());
            sheet::open("Preview", Preview::new(&*preview));
            Ok(())
        }
    }

    #[component]
    struct Preview {
        content: View,
    }

    impl Component for Preview {
        fn view(&self) -> View {
            column(&self.content)
        }
    }

    impl Sheet for Preview {}

    /// Says so when it goes.
    struct Mark(Binding<u32>);

    impl Drop for Mark {
        fn drop(&mut self) {
            self.0.update(|count| *count += 1);
        }
    }

    /// Has a mark in what it worked out.
    #[component]
    struct Marked {
        released: Binding<u32>,
        mark: Memo<Mark>,
    }

    impl Component for Marked {
        fn view(&self) -> View {
            self.mark.get(|| Mark(self.released.clone()));
            text("Marked")
        }
    }

    mod other {
        use super::*;

        /// Another component that is called like that one.
        #[component]
        pub struct Marked;

        impl Component for Marked {
            fn view(&self) -> View {
                text("Not marked")
            }
        }
    }

    #[derive(Default)]
    struct Album {
        chosen: State<u32>,
        given: RefCell<Vec<Weak<Scenes>>>,
        released: State<u32>,
    }

    impl Addon for Album {
        fn setup(app: &mut Setup<Self>) {
            app.page("card", "Card", |album: &Self| column(album.card().id(album.chosen.get())));
            app.page("slow", "Slow", |album: &Self| {
                column(SlowCard::new(album.scenes()).id(album.chosen.get()))
            });
            app.page("marked", "Marked", |album: &Self| match album.chosen.get() {
                0 | 2 => column(Marked::new(&album.released).id("one")),
                1 => column(other::Marked::new().id("one")),
                _ => column(text("Nobody")),
            });
            app.command("Open", |album: &Self| sheet::open("Card", album.card()));
        }
    }

    impl Album {
        fn card(&self) -> Card {
            Card::new(self.scenes())
        }

        fn scenes(&self) -> Rc<Scenes> {
            let scenes = Rc::new(vec![1, 2, 3]);
            self.given.borrow_mut().push(Rc::downgrade(&scenes));
            scenes
        }

        /// How many cards still hold what they were given.
        fn held(&self) -> usize {
            self.given.borrow().iter().filter(|scenes| scenes.upgrade().is_some()).count()
        }
    }

    #[test]
    fn is_nothing_once_no_click_can_be_for_it() {
        let mut app = TestApp::<Album>::new();
        for chosen in 0..20 {
            app.addon(|album| album.chosen.set(chosen));
            assert!(app.page("card").sees("3 scenes"));
        }
        assert!(app.addon(|album| album.given.borrow()[0].upgrade().is_none()));
        assert!(app.addon(Album::held) <= ANSWERS);
        app.leaves(&Place::Page);
        assert_eq!(app.addon(Album::held), 0);
    }

    /// Regression: a handler that was still on its way kept a view in what the component had worked out,
    /// and with that the component.
    #[test]
    fn is_nothing_once_its_last_handler_is_done() {
        let mut app = TestApp::<Album>::new();
        app.page("slow").click("Preview");
        app.addon(|album| album.chosen.set(1));
        app.page("slow");
        app.passes(secs(1));
        assert!(app.sheet().sees("Unfold"), "what the user asked for still comes");
        app.close_sheet();
        app.leaves(&Place::Page);
        assert_eq!(app.addon(Album::held), 0);
    }

    /// Regression: it went while the view was still being drawn, where nothing can be written.
    #[test]
    fn may_write_when_it_goes() {
        let mut app = TestApp::<Album>::new();
        for (chosen, words, released) in
            [(0, "Marked", 0), (1, "Not marked", 1), (2, "Marked", 1), (3, "Nobody", 2)]
        {
            app.addon(|album| album.chosen.set(chosen));
            assert!(app.page("marked").sees(words));
            assert_eq!(app.addon(|album| album.released.get()), released);
        }
        assert!(app.logged().is_empty(), "{:?}", app.logged());
    }

    #[test]
    fn is_nothing_once_its_dialog_is_closed() {
        let mut app = TestApp::<Album>::new();
        app.pick("Open", []);
        app.sheet().click("Unfold");
        assert_eq!(app.addon(Album::held), 1);
        app.close_sheet();
        assert_eq!(app.addon(Album::held), 0);
    }
}
