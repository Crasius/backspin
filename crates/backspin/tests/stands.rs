//! From when to when a component is there: it is drawn, and what it does runs, where its view shows
//! it, and nowhere else.
#![expect(
    clippy::unused_self,
    reason = "a handler is a method, whether it looks at its struct or not"
)]
#![expect(clippy::struct_field_names, reason = "a component is called what it shows")]

use std::rc::Rc;

use backspin::contract::place::Place;
use backspin::prelude::*;
use backspin::test::{Received, TestApp};

/// Counts the seconds it is shown, for the whole add-on.
#[component]
struct Clock {
    seconds: Binding<u32>,
}

impl Component for Clock {
    fn view(&self) -> View {
        text("Clock")
    }

    async fn run(&self) -> Result {
        loop {
            app::sleep(secs(1)).await?;
            self.seconds.set(self.seconds.get() + 1);
        }
    }
}

/// Loads something as soon as it is shown.
#[component]
struct Loader {
    name: String,
    starts: Binding<u32>,
    is_loaded: State<bool>,
}

impl Component for Loader {
    fn view(&self) -> View {
        let words = if self.is_loaded.get() { "is here" } else { "is on its way" };
        text(format!("{} {words}", self.name))
    }

    #[expect(
        clippy::unused_async_trait_impl,
        reason = "what never waits once began again and again"
    )]
    async fn run(&self) -> Result {
        self.starts.set(self.starts.get() + 1);
        assert!(self.starts.get() < 20, "it begins again and again");
        self.is_loaded.set(true);
        Ok(())
    }
}

/// What is in it is there while it is open.
#[component]
struct Folder {
    children: Vec<View>,
    #[default(false)]
    begins_open: bool,
    #[default(begins_open)]
    is_open: State<bool>,
}

impl Component for Folder {
    fn view(&self) -> View {
        let words = if self.is_open.get() { "Fold" } else { "Unfold" };
        let inside = self.is_open.get().then(|| column(&self.children));
        column((button(words).on_click(Self::flip), inside))
    }
}

impl Folder {
    fn flip(&self) {
        self.is_open.update(|is_open| *is_open = !*is_open);
    }
}

impl Sheet for Folder {}

/// A button that counts its clicks.
#[component]
struct Counter {
    name: String,
    clicks: State<u32>,
}

impl Component for Counter {
    fn view(&self) -> View {
        button(format!("{}: {}", self.name, self.clicks.get())).on_click(Self::click)
    }
}

impl Counter {
    fn click(&self) {
        self.clicks.update(|clicks| *clicks += 1);
    }
}

#[derive(Default)]
struct Match {
    seconds: State<u32>,
    starts: State<u32>,
    round: State<u32>,
    summary: Memo<View>,
    names: State<Vec<String>>,
}

impl Addon for Match {
    fn setup(app: &mut Setup<Self>) {
        app.page("summary", "Summary", Self::summary);
        app.page("other", "Other", Self::summary);
        app.page("folder", "Folder", Self::folder);
        app.page("dialog", "Dialog", Self::dialog);
        app.page("list", "List", Self::list);
        app.page("keyed", "Keyed", Self::keyed);
        app.page("counters", "Counters", Self::counters);
    }
}

impl Match {
    fn summary(&self) -> View {
        let summary: Rc<View> = self.summary.get(|| {
            let round = self.round.get();
            let loader = Loader::new(format!("Round {round}"), &self.starts);
            column((loader, Counter::new("Seen")))
        });
        column((&*summary, button("Next round").on_click(Self::next_round)))
    }

    fn next_round(&self) {
        self.round.update(|round| *round += 1);
    }

    fn folder(&self) -> View {
        column(Folder::new(Clock::new(&self.seconds)))
    }

    fn dialog(&self) -> View {
        column((
            button("Open").on_click(Self::open_folder),
            button("Open a clock").on_click(Self::open_clock),
        ))
    }

    fn open_folder(&self) {
        sheet::open("Folder", Folder::new((Clock::new(&self.seconds), Counter::new("In it"))));
    }

    fn open_clock(&self) {
        sheet::open("Clock", Folder::new(Clock::new(&self.seconds)).begins_open(true));
    }

    fn list(&self) -> View {
        let names = self.names.get();
        list(names.len(), 20.0, |at| Counter::new(&names[at]).id(&names[at]))
    }

    /// The rows are no components, and say themselves which is which.
    fn keyed(&self) -> View {
        let names = self.names.get();
        list(names.len(), 20.0, |at| row(Counter::new(&names[at])).key(&names[at]))
    }

    fn counters(&self) -> View {
        column(self.names.get().into_iter().map(|name| Counter::new(&name).id(name)))
    }
}

fn app() -> TestApp<Match> {
    TestApp::new()
}

fn seconds(app: &mut TestApp<Match>) -> u32 {
    app.addon(|game| game.seconds.get())
}

#[test]
fn a_component_in_a_memo_begins_once_and_remembers_for_each_view_that_shows_it() {
    let mut app = app();
    let mut page = app.page("summary");
    assert!(page.sees("Round 0 is here"), "{}", page.text());
    page.click("Seen: 0").click("Next round");
    assert!(page.sees("Round 1 is here"), "it is the same one with a new input: {}", page.text());
    assert!(page.sees("Seen: 1"), "{}", page.text());
    assert_eq!(app.addon(|game| game.starts.get()), 1);

    let mut other = app.page("other");
    assert!(other.sees("Seen: 0"), "another view has one of its own: {}", other.text());
    other.click("Seen: 0").click("Seen: 1");
    assert!(app.page("summary").sees("Seen: 1"));
}

#[test]
fn what_is_folded_away_does_nothing() {
    let mut app = app();
    app.page("folder").outside(|app| app.passes(secs(3)));
    assert_eq!(seconds(&mut app), 0, "nobody sees the clock");
    app.page("folder").click("Unfold").outside(|app| app.passes(secs(2)));
    assert_eq!(seconds(&mut app), 2);
    app.page("folder").click("Fold").outside(|app| app.passes(secs(2)));
    assert_eq!(seconds(&mut app), 2);
}

#[test]
fn a_dialog_runs_what_was_made_for_it_and_forgets_what_is_folded_away() {
    let mut app = app();
    app.page("dialog").click("Open");
    app.sheet().outside(|app| app.passes(secs(3)));
    assert_eq!(seconds(&mut app), 0);
    app.sheet().click("Unfold").click("In it: 0").outside(|app| app.passes(secs(2)));
    assert_eq!(seconds(&mut app), 2);
    assert!(app.sheet().sees("In it: 1"));
    app.sheet().click("Fold").click("Unfold").outside(|app| app.passes(secs(1)));
    assert_eq!(seconds(&mut app), 3, "it began anew, once");
    assert!(app.sheet().sees("In it: 0"));
}

#[test]
fn what_a_part_of_a_dialog_does_ends_when_the_dialog_closes() {
    let mut app = app();
    app.page("dialog").click("Open a clock");
    app.sheet().outside(|app| app.passes(secs(2)));
    assert_eq!(seconds(&mut app), 2);
    app.close_sheet();
    app.passes(secs(5));
    assert_eq!(seconds(&mut app), 2);
}

#[test]
fn an_id_goes_with_its_row_in_a_list() {
    for page in ["list", "keyed", "counters"] {
        let mut app = app();
        app.addon(|game| game.names.set(["Ana", "Ben"].map(String::from).into()));
        app.page(page).click("Ben: 0");
        app.addon(|game| game.names.update(|names| _ = names.remove(0)));
        assert!(app.page(page).sees("Ben: 1"), "{page}: {}", app.page(page).text());
    }
}

// ---- What is handed on ---------------------------------------------------------------------------

/// Says whether anybody listens.
#[component]
struct Bar {
    on_pick: Output<u32>,
}

impl Component for Bar {
    fn view(&self) -> View {
        text(if self.on_pick.is_heard() { "Pick one" } else { "Look at it" })
    }
}

/// Hands on what its bar says.
#[component]
struct Bars {
    on_pick: Output<u32>,
}

impl Component for Bars {
    fn view(&self) -> View {
        column(Bar::new().on_pick(&self.on_pick))
    }
}

#[test]
fn an_output_nobody_listens_to_says_so_however_often_it_is_handed_on() {
    assert!(TestApp::component(Bars::new()).sees("Look at it"));
    let picked = Received::default();
    assert!(TestApp::component(Bars::new().on_pick(&picked)).sees("Pick one"));
}

/// A line under a title.
#[component]
struct Heading {
    title: String,
    subtitle: Option<String>,
    #[default]
    note: String,
}

impl Component for Heading {
    fn view(&self) -> View {
        column((text(&self.title), self.subtitle.as_ref().map(text), text(&self.note)))
    }
}

#[test]
fn words_can_be_left_out() {
    assert!(TestApp::component(Heading::new("Ace")).sees("Ace"));
    let heading = Heading::new("Ace").subtitle("On Harbor").note("Watch it");
    let heading = TestApp::component(heading);
    assert!(heading.sees("On Harbor") && heading.sees("Watch it"));
}

/// Regression: a page that is another one now went on with what the user did in the one before.
mod pages {
    use super::*;

    #[component]
    struct Notes {
        player: String,
        seconds: Binding<u32>,
        words: State<String>,
    }

    impl Component for Notes {
        fn view(&self) -> View {
            column((text(&self.player), field(&self.words).hint("Your words")))
        }

        async fn run(&self) -> Result {
            app::sleep(secs(1)).await?;
            self.seconds.set(self.seconds.get() + 1);
            Ok(())
        }
    }

    #[derive(Default)]
    struct League {
        player: State<String>,
        seconds: State<u32>,
    }

    impl Addon for League {
        fn setup(app: &mut Setup<Self>) {
            app.page("notes", "Notes", Self::notes);
        }
    }

    impl League {
        fn notes(&self) -> Notes {
            Notes::new(self.player.get(), &self.seconds).id(self.player.get())
        }
    }

    #[test]
    fn a_page_with_another_id_is_another_page() {
        let mut app = TestApp::<League>::new();
        app.addon(|league| league.player.set("Ana".into()));
        app.page("notes").types("Hold the ramp").outside(|app| app.passes(secs(1)));
        app.addon(|league| league.player.set("Ben".into()));
        assert!(!app.page("notes").sees("Hold the ramp"), "{}", app.page("notes").text());
        app.passes(secs(1));
        assert_eq!(app.addon(|league| league.seconds.get()), 2, "what it does began anew");

        app.page("notes").types("Good call");
        app.leaves(&Place::Page);
        app.addon(|league| league.player.set("Ana".into()));
        assert!(!app.page("notes").sees("Good call"), "{}", app.page("notes").text());
    }

    /// Regression: what was kept waited on, and came back when the user turned to the same player again,
    /// long after they had opened the page for another one.
    #[test]
    fn what_was_kept_of_a_page_is_for_the_first_one_that_opens_there() {
        let mut app = TestApp::<League>::new();
        app.addon(|league| league.player.set("Ana".into()));
        app.page("notes").types("Hold the ramp");
        app.leaves(&Place::Page);
        for player in ["Ben", "Ana"] {
            app.addon(|league| league.player.set(player.into()));
            let page = app.page("notes");
            assert!(page.sees(player) && !page.sees("Hold the ramp"), "{}", page.text());
        }
    }
}

/// What the user saved is not lost because the row they began in is gone meanwhile.
mod a_row_that_is_gone {
    use super::*;

    /// A dialog that asks for a new name.
    #[component]
    struct Rename {
        on_save: Output<String>,
        new_name: State<String>,
    }

    impl Component for Rename {
        fn view(&self) -> View {
            column((field(&self.new_name).hint("New name"), button("Save").on_click(Self::save)))
        }
    }

    impl Sheet for Rename {}

    impl Rename {
        fn save(&self) {
            self.on_save.send(self.new_name.get());
            sheet::close();
        }
    }

    #[component]
    struct Name {
        name: String,
        on_rename: Output<String>,
        is_saved: State<bool>,
    }

    impl Component for Name {
        fn view(&self) -> View {
            let words = if self.is_saved.get() { "Saved" } else { "As it was" };
            row((button(&self.name).on_click(Self::open), text(words)))
        }
    }

    impl Name {
        fn open(&self) {
            sheet::open("Rename", Rename::new().on_save(Self::renamed));
        }

        fn renamed(&self, new_name: String) {
            self.is_saved.set(true);
            self.on_rename.send(new_name);
        }
    }

    #[derive(Default)]
    struct Team {
        is_shown: State<bool>,
        renamed: State<Vec<String>>,
    }

    impl Addon for Team {
        fn setup(app: &mut Setup<Self>) {
            app.page("team", "Team", Self::team);
        }
    }

    impl Team {
        fn team(&self) -> View {
            let rename = |new_name: &str| Name::new(new_name).on_rename(Self::rename);
            column(self.is_shown.get().then(|| rename("Ana")))
        }

        fn rename(&self, new_name: String) {
            self.renamed.update(|all| all.push(new_name));
        }
    }

    #[test]
    fn still_hears_what_the_user_saved_in_its_dialog() {
        let mut app = TestApp::<Team>::new();
        app.addon(|team| team.is_shown.set(true));
        app.page("team").click("Ana");
        app.addon(|team| team.is_shown.set(false));
        assert!(!app.page("team").sees("Ana"));
        app.sheet().types("Cem").click("Save");
        assert_eq!(app.addon(|team| team.renamed.get()), ["Cem"]);

        app.addon(|team| team.is_shown.set(true));
        assert!(app.page("team").sees("As it was"), "what it remembered went with it");
    }
}
