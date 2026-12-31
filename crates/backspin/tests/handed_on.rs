//! What is made in one place and shown in another. A copy of a component is one of its own wherever it
//! ends up, and what two say of the same view counts as if one had said it.

use backspin::contract::message::Level;
use backspin::prelude::*;
use backspin::test::TestApp;

/// A button that counts its clicks and knows whether that is an even number.
#[component]
#[derive(Clone)]
struct Counter {
    clicks: State<u32>,
    is_even: Memo<bool>,
}

impl Component for Counter {
    fn view(&self) -> View {
        let is_even = *self.is_even.get(|| self.clicks.get().is_multiple_of(2));
        let words = if is_even { "even" } else { "odd" };
        button(format!("{words} {}", self.clicks.get())).on_click(Self::click)
    }
}

impl Counter {
    fn click(&self) {
        self.clicks.update(|clicks| *clicks += 1);
    }
}

impl Sheet for Counter {}

/// Opens the counter it was given, as often as somebody asks.
#[component]
struct OpenCounter {
    counter: Counter,
}

impl Component for OpenCounter {
    fn view(&self) -> View {
        button("Open").on_click(Self::open)
    }
}

impl OpenCounter {
    fn open(&self) {
        sheet::open("Counter", self.counter.clone());
    }
}

/// Counts the seconds it is open.
#[component]
struct Pulse {
    seconds: Binding<u32>,
}

impl Component for Pulse {
    fn view(&self) -> View {
        text("Pulse")
    }

    async fn run(&self) -> Result {
        loop {
            app::sleep(secs(1)).await?;
            self.seconds.update(|seconds| *seconds += 1);
        }
    }
}

/// Words that hear a click and open something of their own.
#[component]
struct Badge {
    seconds: Binding<u32>,
    on_apply: Output,
}

impl Component for Badge {
    fn view(&self) -> View {
        text("Apply").on(Click, &self.on_apply).tip(Pulse::new(&self.seconds)).into_view()
    }
}

/// Saves, which does not work, for whoever wants to know when.
#[component]
struct Save;

impl Component for Save {
    fn view(&self) -> View {
        text("Save").on(Click, Self::save).into_view()
    }
}

impl Save {
    #[expect(clippy::unused_self, reason = "it is a handler of the component")]
    fn save(&self) -> Result {
        Err(Error::new("The disk is full"))
    }
}

/// Shows what it is given, on a page or in a dialog.
#[component]
struct Pane {
    child: View,
}

impl Component for Pane {
    fn view(&self) -> View {
        self.child.clone()
    }
}

impl Sheet for Pane {}

/// A long list, made by the component that shows it.
#[component]
struct Rounds {
    count: usize,
}

impl Component for Rounds {
    fn view(&self) -> View {
        list(self.count, 20.0, |at| text(at.to_string()))
    }
}

struct Match {
    ids: State<Vec<u32>>,
    heard: State<Vec<&'static str>>,
    seconds: State<u32>,
    rounds: Memo<View>,
    list: Memo<View>,
}

impl Default for Match {
    fn default() -> Self {
        let (heard, seconds) = (State::default(), State::default());
        let (rounds, list) = (Memo::default(), Memo::default());
        Self { ids: State::new(vec![10, 20]), heard, seconds, rounds, list }
    }
}

impl Addon for Match {
    fn setup(app: &mut Setup<Self>) {
        app.page("template", "Template", Self::template);
        app.page("copies", "Copies", || {
            let counter = Counter::new();
            column((counter.clone().id("left"), counter.id("right")))
        });
        app.page("dialogs", "Dialogs", || OpenCounter::new(Counter::new()));
        app.page("badge", "Badge", Self::badge);
        app.page("save", "Save", || Save::new().into_view().on(Click, Self::count_the_attempt));
        app.page("pins", "Pins", Self::pins);
        app.page("scores", "Scores", Self::scores);
        app.page("rounds", "Rounds", |game: &Self| {
            column(&*game.rounds.get(|| Rounds::new(300).into_view()))
        });
        app.page("list", "List", |game: &Self| {
            column(&*game.list.get(|| list(300, 20.0, |at| text(at.to_string()))))
        });
    }
}

impl Match {
    /// Every row is a copy of the same view.
    fn template(&self) -> View {
        let counter = Counter::new().into_view();
        column(each(self.ids.get(), |id| *id, |_| counter.clone()))
    }

    /// The badge and whoever uses it both want the click and the tip.
    fn badge(&self) -> View {
        let badge = Badge::new(&self.seconds).on_apply(Self::hear.with("the badge"));
        badge.into_view().on(Click, Self::hear.with("the page")).tip(text("Help"))
    }

    fn hear(&self, who: &'static str) {
        self.heard.update(|heard| heard.push(who));
    }

    async fn count_the_attempt(&self) -> Result {
        app::sleep(secs(1)).await?;
        self.hear("the attempt");
        Err(Error::new("Nobody counts them"))
    }

    /// A row and a list that are called alike, with counters whose ids look like the names of others.
    #[expect(clippy::unused_self, reason = "it is a page of the add-on")]
    fn pins(&self) -> View {
        let counters = || column((Counter::new().id("round"), Counter::new().id("round.2")));
        let pins = each(["all"], |name| *name, |_| counters());
        column((column(pins), keyed_list("all", 1, 24.0, |_| Counter::new().id("round"))))
    }

    /// The page makes the list, and a dialog shows it.
    #[expect(clippy::unused_self, reason = "it is a page of the add-on")]
    fn scores(&self) -> View {
        let scores = list(300, 20.0, |at| text(at.to_string()));
        button("Open").on_click(move || sheet::open("Scores", Pane::new(&scores))).into_view()
    }
}

/// Regression: both rows were known by the place the view was made in, so the second one went on with
/// what the first had counted.
#[test]
fn rows_that_are_copies_of_one_view_stay_apart() {
    let mut app = TestApp::<Match>::new();
    app.page("template").click("even 0");
    assert!(app.page("template").sees("odd 1"));
    app.addon(|game| game.ids.update(|ids| ids.retain(|id| *id == 20)));
    let page = app.page("template");
    assert!(page.sees("even 0") && !page.sees("odd 1"), "{}", page.text());
}

/// Regression: a component that is `Clone` gave its state to its copy, so a click on one counted for
/// both.
#[test]
fn a_copy_of_a_component_has_a_state_of_its_own() {
    let mut app = TestApp::<Match>::new();
    let mut page = app.page("copies");
    page.click("even 0");
    assert!(page.sees("odd 1") && page.sees("even 0"), "{}", page.text());
}

/// Regression: a dialog went on with what an earlier one had counted, where both were copies of one
/// component.
#[test]
fn a_dialog_begins_anew_each_time_it_opens() {
    let mut app = TestApp::<Match>::new();
    app.page("dialogs").click("Open");
    app.sheet().click("even 0");
    assert!(app.sheet().sees("odd 1"));
    app.close_sheet();

    app.page("dialogs").click("Open");
    assert!(app.sheet().sees("even 0"), "the first one is closed: {}", app.sheet().text());
    app.page("dialogs").click("Open");
    app.sheet().click("even 0").click("odd 1");
    assert!(app.sheet().sees("even 2"));
    app.close_sheet();
    assert!(app.sheet().sees("even 0"), "the one below stays: {}", app.sheet().text());
}

/// Regression: what the component had said was sent before the other word for it counted. Its tip went
/// on although nobody could open it, and only the later one of two clicks was heard.
#[test]
fn what_both_say_of_a_view_is_said_of_one() {
    let mut app = TestApp::<Match>::new();
    app.page("badge").by_hand("Apply", Click).outside(|app| app.passes(secs(3)));
    let (heard, seconds) = app.addon(|game| (game.heard.get(), game.seconds.get()));
    assert_eq!(heard, ["the badge", "the page"]);
    assert_eq!(seconds, 0, "the badge's own tip has made way for another one");
    assert!(!app.holds(|_| true), "nothing of it is on its way");
}

/// Regression: the second handler was never begun when the first one failed, so a click was lost.
#[test]
fn both_hear_a_click_although_the_first_one_fails() {
    let mut app = TestApp::<Match>::new();
    app.page("save").by_hand("Save", Click).outside(|app| app.passes(secs(1)));
    assert_eq!(app.addon(|game| game.heard.get()), ["the attempt"]);
    assert_eq!(app.failed(), ["The disk is full", "Nobody counts them"]);
}

/// Regression: a list, a row and a counter each made a name out of what their author called them, and
/// two of the names were one. The counter in the list was that of a pin.
#[test]
fn what_an_author_calls_something_is_never_the_name_of_another_thing() {
    let mut app = TestApp::<Match>::new();
    let mut page = app.page("pins");
    page.click("even 0").click("even 0");
    assert!(page.sees("even 0"), "nobody clicked the one in the list: {}", page.text());
    page.click("even 0");
    assert!(!page.sees("even 0") && !page.sees("even 2"), "{}", page.text());
}

/// Regression: a component that was opened alone went on with the state of the one it is a copy of, and
/// nowhere else does one.
#[test]
fn a_component_that_a_test_opens_begins_anew_as_in_the_app() {
    let counter = Counter::new();
    TestApp::component(counter.clone()).click("even 0");
    assert!(TestApp::component(counter).sees("even 0"));
}

fn is_told_of_a_list(app: &TestApp<Match>) -> bool {
    let mut warnings = app.logged().iter().filter(|(level, _)| *level == Level::Warning);
    warnings.any(|(_, text)| text.starts_with("`list(..)`") && text.contains("component"))
}

/// Regression: such a list stayed at its first rows however far the user scrolled, and nobody said why.
#[test]
fn a_list_that_is_made_in_a_memo_is_told_to_the_author() {
    let mut app = TestApp::<Match>::new();
    assert!(app.page("rounds").sees("39"));
    assert!(!is_told_of_a_list(&app), "the component there makes its list when it is shown");
    assert!(app.page("list").sees("39"));
    assert!(is_told_of_a_list(&app), "{:?}", app.logged());
}

/// Regression: the page heard which rows the user wants to see in the dialog, and nobody said so.
#[test]
fn a_list_that_another_view_shows_is_told_to_the_author() {
    let mut app = TestApp::<Match>::new();
    app.page("scores").click("Open");
    assert!(!is_told_of_a_list(&app), "nobody sees it yet");
    assert!(app.sheet().sees("39"));
    assert!(is_told_of_a_list(&app), "{:?}", app.logged());
}
