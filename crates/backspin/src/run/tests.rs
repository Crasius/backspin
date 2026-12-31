//! The runtime message by message, as the host talks to it.

use std::cell::Cell;

use backspin_contract::clip::{Clip, ClipId};
use backspin_contract::message::{Changed, FromAddon, Ticket, ToAddon, ViewId};
use backspin_contract::op::{Answer, Op, Question, Words};
use backspin_contract::place::{Content, Place, Subject};
use backspin_contract::view::Value;
use backspin_contract::{Blob, decode};

use crate::prelude::*;
use crate::run::{self, program};
use crate::test::TestApp;

/// Two values, and a page that shows the first and looks at the second only when it is asked to.
#[derive(Default)]
struct Counter {
    count: State<u32>,
    other: State<u32>,
    looks_at_other: State<bool>,
    drawn: Cell<u32>,
    twice: Memo<u32>,
    worked: Cell<u32>,
}

impl Addon for Counter {
    fn setup(app: &mut Setup<Self>) {
        app.page("count", "Count", Self::page);
        app.page("twice", "Twice", |own: &Self| text(own.twice().to_string()));
        app.page("day", "Day", || text(t!("month.may")));
        app.command("Wait", Self::wait);
    }
}

impl Counter {
    fn page(&self) -> View {
        self.drawn.set(self.drawn.get() + 1);
        let count = self.count.get();
        let other = self.looks_at_other.get().then(|| self.other.get().to_string());
        column((text(count.to_string()), other, button("More").on_click(Self::add.with(count))))
    }

    /// Adds one to what the button was drawn with.
    fn add(&self, drawn_with: u32) {
        self.count.set(drawn_with + 1);
    }

    /// Twice the first value, and in it what time it is.
    fn twice(&self) -> u32 {
        let work = || {
            self.worked.set(self.worked.get() + 1);
            app::now();
            self.count.get() * 2
        };
        *self.twice.get(work)
    }

    async fn wait(&self) -> Result {
        let _job = jobs::start("Waiting");
        app::sleep(secs(5)).await
    }
}

/// A line in the quick settings that puts something away when the user leaves them.
#[derive(Default)]
struct Leaves {
    is_open: State<bool>,
    left: Cell<u32>,
}

impl Addon for Leaves {
    fn setup(app: &mut Setup<Self>) {
        app.quick("Line", Self::line).on_close(Self::leave);
    }
}

impl Leaves {
    fn line(&self) -> View {
        if self.is_open.get() {
            return text("Open").into_view();
        }
        button("Open it").on_click(|own: &Self| own.is_open.set(true)).into_view()
    }

    fn leave(&self) {
        self.left.set(self.left.get() + 1);
        self.is_open.set(false);
    }
}

const VIEW: ViewId = ViewId(1);

fn begin() {
    program::begin::<Counter>("counter", std::rc::Rc::new(|question| question.unanswered()));
}

fn show(view: ViewId) -> Vec<FromAddon> {
    run::handle(ToAddon::Show { view, contribution: "count".into(), subject: Subject::None })
}

/// The revision and the words of every answer for a view; no words when it looks as before.
fn shown(answers: &[FromAddon]) -> Vec<(u64, Vec<String>)> {
    let read = |content: &Blob| match decode(&content.0) {
        Ok(Content::View(node)) => node.words().into_iter().map(str::to_owned).collect(),
        _ => Vec::new(),
    };
    let shown = answers.iter().filter_map(|answer| match answer {
        FromAddon::Shown { revision, content, .. } => Some((*revision, read(content))),
        _ => None,
    });
    shown.collect()
}

fn click(revision: u64) -> Vec<FromAddon> {
    run::handle(ToAddon::Act { view: VIEW, revision, action: 0, value: Value::None })
}

fn counter() -> std::rc::Rc<Counter> {
    inject::<Counter>()
}

#[test]
fn a_view_is_drawn_again_only_for_what_it_read_the_last_time() {
    begin();
    show(VIEW);
    let own = counter();
    own.other.set(1);
    assert!(run::go_on().is_empty(), "it did not look at the other one");
    own.looks_at_other.set(true);
    own.other.set(2);
    own.count.set(7);
    // Three changes in one turn are one picture.
    assert_eq!(shown(&run::go_on()), [(2, vec!["7".into(), "2".into(), "More".into()])]);
    own.looks_at_other.set(false);
    run::go_on();
    // Who no longer looks is found out by the next change, which costs one drawing.
    own.other.set(3);
    run::go_on();
    let before = own.drawn.get();
    own.other.set(4);
    run::go_on();
    assert_eq!(own.drawn.get(), before, "it does not look at it any more");
}

#[test]
fn what_was_worked_out_holds_for_all_until_what_it_read_changes() {
    begin();
    let twice = |view| ToAddon::Show { view, contribution: "twice".into(), subject: Subject::None };
    run::handle(twice(VIEW));
    run::handle(twice(ViewId(2)));
    let own = counter();
    assert_eq!((own.twice(), own.worked.get()), (0, 1), "once for two views and a handler");
    own.other.set(1);
    assert_eq!(shown(&run::go_on()).len(), 0);
    own.count.set(2);
    let four = vec!["4".to_owned()];
    assert_eq!(shown(&run::go_on()), [(2, four.clone()), (2, four)], "its readers follow");
    assert_eq!(own.worked.get(), 2);
    run::handle(ToAddon::Changed(Changed::Day));
    assert_eq!(own.worked.get(), 3, "it asked for the time");
}

#[test]
fn a_view_that_said_a_word_is_drawn_again_in_the_new_language_and_asks_for_it_once() {
    let language = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let asked = std::rc::Rc::new(Cell::new(0));
    let (speaks, asks) = (language.clone(), asked.clone());
    let host = move |question: Question| {
        if question != Question::Words {
            return question.unanswered();
        }
        asks.set(asks.get() + 1);
        let language = speaks.borrow().clone();
        let words = Words { language, ..Words::default() };
        Answer::Words((!words.language.is_empty()).then(|| Box::new(words)))
    };
    program::begin::<Counter>("counter", std::rc::Rc::new(host));
    let day = |view| ToAddon::Show { view, contribution: "day".into(), subject: Subject::None };
    assert_eq!(shown(&run::handle(day(VIEW))), [(1, vec!["May".into()])]);
    show(ViewId(2));
    let drawn = counter().drawn.get();
    language.replace("de".to_owned());
    let changed = || run::handle(ToAddon::Changed(Changed::Language));
    assert_eq!(shown(&changed()), [(2, vec!["Mai".into()])]);
    assert_eq!(counter().drawn.get(), drawn, "the other page says no word of a file");
    run::handle(day(ViewId(3)));
    assert_eq!(asked.get(), 2, "once for each language");
    language.replace(String::new());
    assert_eq!(shown(&changed()).len(), 2);
}

#[test]
fn a_view_that_looks_as_before_travels_as_a_revision_only() {
    begin();
    show(VIEW);
    counter().count.set(0);
    let answers = run::go_on();
    assert!(
        matches!(&answers[..], [FromAddon::Shown { revision: 2, content, .. }] if content.0.is_empty()),
        "{answers:?}"
    );
    // Who asks for the whole of it again gets it, and the counting goes on.
    assert_eq!(shown(&show(VIEW)), [(3, vec!["0".into(), "More".into()])]);
}

#[test]
fn a_click_means_what_the_user_saw_up_to_some_pictures_back() {
    begin();
    show(VIEW);
    // Regression: a page drawn twice in a row while a clip went through lost the click between.
    for count in 10..17 {
        counter().count.set(count);
        run::go_on();
    }
    // Drawn with 0, clicked when 16 already stood there.
    assert_eq!(shown(&click(1)), [(9, vec!["1".into(), "More".into()])]);
    assert!(click(1).is_empty(), "further back nobody knows any more what it meant");
    assert_eq!(counter().count.get(), 1);
    run::handle(ToAddon::Hide(VIEW));
    assert!(click(9).is_empty(), "the view is gone");
}

#[test]
fn a_click_on_a_clip_that_changed_meanwhile_counts_and_one_on_another_clip_does_not() {
    #[derive(Default)]
    struct Titles(State<Vec<String>>);
    impl Titles {
        fn picked(&self, title: String) {
            self.0.update(|all| all.push(title));
        }
    }
    impl Addon for Titles {
        fn setup(app: &mut Setup<Self>) {
            app.clip_details("Title", |_: &Self, clip: &Clip| {
                button(&clip.title).on_click(Self::picked.with(clip.title.clone()))
            })
            .id("title");
        }
    }
    program::begin::<Titles>("titles", std::rc::Rc::new(|question| question.unanswered()));
    let show = |id: u128, title: &str| {
        let clip = Clip { id: ClipId(id), title: title.to_owned(), ..Clip::default() };
        let (view, contribution) = (VIEW, "title".to_owned());
        run::handle(ToAddon::Show { view, contribution, subject: Subject::Clip(Box::new(clip)) })
    };
    assert_eq!(shown(&show(1, "Ace")), [(1, vec!["Ace".into()])]);
    show(1, "Clutch");
    click(1);
    show(2, "Other");
    click(2);
    click(3);
    assert_eq!(inject::<Titles>().0.get(), ["Ace", "Other"]);
}

#[test]
fn a_component_keeps_what_it_remembers_until_the_view_is_about_another_clip() {
    #[component]
    struct Pressed {
        times: State<u32>,
    }
    impl Component for Pressed {
        fn view(&self) -> View {
            button(self.times.get().to_string()).on_click(Self::press)
        }
    }
    impl Pressed {
        fn press(&self) {
            self.times.update(|times| *times += 1);
        }
    }
    #[derive(Default)]
    struct Presses;
    impl Addon for Presses {
        fn setup(app: &mut Setup<Self>) {
            app.clip_details("Pressed", Pressed::new).id("pressed");
        }
    }
    program::begin::<Presses>("presses", std::rc::Rc::new(|question| question.unanswered()));
    let show = |id: u128, title: &str| {
        let clip = Clip { id: ClipId(id), title: title.to_owned(), ..Clip::default() };
        let (view, contribution) = (VIEW, "pressed".to_owned());
        run::handle(ToAddon::Show { view, contribution, subject: Subject::Clip(Box::new(clip)) })
    };
    show(1, "Ace");
    assert_eq!(shown(&click(1)), [(2, vec!["1".into()])]);
    assert_eq!(shown(&show(1, "Renamed")), [(3, vec!["1".into()])], "it is the same clip");
    let again = shown(&show(1, "Renamed"));
    assert_eq!(again, [(4, vec!["1".into()])], "asked for once more, it sends the whole of it");
    assert_eq!(shown(&show(2, "Clutch")), [(5, vec!["0".into()])]);
}

#[test]
fn what_a_handler_holds_ends_with_it() {
    begin();
    let started =
        run::handle(ToAddon::Run { contribution: "command-wait".into(), subject: Subject::None });
    let [
        FromAddon::Do { ticket: job, op: Op::Job { .. } },
        FromAddon::Do { ticket: sleep, op: Op::Sleep(_) },
    ] = &started[..]
    else {
        panic!("{started:?}")
    };
    let ended = run::handle(ToAddon::Done { ticket: *sleep, result: Ok(Blob::default()) });
    assert_eq!(ended, [FromAddon::Cancel(*job)], "the job ends, the sleep had ended already");
    assert!(
        run::handle(ToAddon::Done { ticket: Ticket(99), result: Ok(Blob::default()) }).is_empty(),
        "an answer nobody waits for"
    );
}

#[test]
fn a_list_asks_for_the_rows_in_view() {
    #[derive(Default)]
    struct Rows;
    impl Addon for Rows {
        fn setup(app: &mut Setup<Self>) {
            app.page("count", "Count", || list(3000, 20.0, |at| text(at.to_string())));
        }
    }
    program::begin::<Rows>("rows", std::rc::Rc::new(|question| question.unanswered()));
    let first = shown(&show(VIEW));
    assert_eq!((first[0].1[0].as_str(), first[0].1.len()), ("0", 40));
    let value = Value::Range { first: 2990, count: 40 };
    let further = run::handle(ToAddon::Act { view: VIEW, revision: 1, action: 0, value });
    assert_eq!((shown(&further)[0].1[0].as_str(), shown(&further)[0].1.len()), ("2990", 10));
}

/// Regression: two lists of a view shared what their rows remember and which rows the app wants.
#[test]
fn the_lists_of_a_view_have_nothing_in_common() {
    #[derive(Default)]
    struct Lists;
    impl Addon for Lists {
        fn setup(app: &mut Setup<Self>) {
            let row = |list: &'static str| {
                move |at: usize| text(format!("{list} {}", local("name", at + list.len()).get()))
            };
            app.page("count", "Count", move || {
                let of = |name: &'static str| keyed_list(name, 300, 20.0, row(name));
                column((of("one"), of("three"), scope("inside", || of("one"))))
            });
        }
    }
    program::begin::<Lists>("lists", std::rc::Rc::new(|question| question.unanswered()));
    let first = shown(&show(VIEW));
    let begin = |all: &[String]| [0, 40, 80].map(|at| all[at].clone());
    assert_eq!(begin(&first[0].1), ["one 3", "three 5", "one 3"]);
    let value = Value::Range { first: 100, count: 40 };
    let further = run::handle(ToAddon::Act { view: VIEW, revision: 1, action: 0, value });
    assert_eq!(begin(&shown(&further)[0].1), ["one 103", "three 5", "one 3"]);
}

/// Regression: a drag whose view went away never ended for who heard its start, and the next one
/// with the same number went to that one.
#[test]
fn whoever_hears_the_start_of_a_drag_hears_its_end() {
    #[derive(Default)]
    struct Drags {
        heard: State<Vec<(&'static str, Phase)>>,
    }
    impl Addon for Drags {
        fn setup(app: &mut Setup<Self>) {
            app.page("count", "Count", || {
                let card = |name: &'static str| text(name).on(Drag, Self::dragged.with(name));
                column((card("one"), card("two")))
            });
        }
    }
    impl Drags {
        fn dragged(&self, name: &'static str, hand: HandAt) {
            self.heard.update(|own| own.push((name, hand.phase)));
        }
    }
    program::begin::<Drags>("drags", std::rc::Rc::new(|question| question.unanswered()));
    let act = |action, phase| {
        let value = Value::Hand(HandAt { grip: 1, phase, ..HandAt::default() });
        run::handle(ToAddon::Act { view: VIEW, revision: 1, action, value });
    };
    show(VIEW);
    act(0, Phase::Start);
    act(1, Phase::Start);
    act(0, Phase::Move);
    run::handle(ToAddon::Hide(VIEW));
    let expected = [
        ("one", Phase::Start),
        ("two", Phase::Start),
        ("two", Phase::Move),
        ("two", Phase::Cancel),
    ];
    assert_eq!(inject::<Drags>().heard.get(), expected);
}

#[test]
fn what_one_app_drops_while_another_is_at_work_is_its_own() {
    let mut one = TestApp::<Counter>::new();
    let mut other = TestApp::<Counter>::new();
    let dropped = one.addon(|_| run::work_only(Op::Sleep(secs(1))));

    other.addon(|own| {
        let kept = run::work_only(Op::Sleep(secs(1)));
        assert_eq!(kept.ticket(), dropped.ticket(), "both count from the start");
        drop(dropped);
        let count = own.count.clone();
        spawn(async move {
            kept.await?;
            count.set(7);
            Ok(())
        });
    });
    other.passes(secs(1));

    other.addon(|own| assert_eq!(own.count.get(), 7));
    assert_eq!(one.failed(), [""; 0]);
}

#[test]
fn what_a_newer_backspin_says_is_passed_over_with_a_line_and_the_work_goes_on() {
    begin();
    let logged = |answers: &[FromAddon]| {
        answers.iter().filter(|own| matches!(own, FromAddon::Log { .. })).count()
    };
    assert_eq!(logged(&run::handle(ToAddon::Newer)), 1);
    assert_eq!(logged(&run::handle(ToAddon::Newer)), 0, "it is said once");
    assert_eq!(logged(&run::handle(ToAddon::Changed(Changed::Newer))), 1);
    let (view, contribution) = (ViewId(7), "count".to_owned());
    let newer = run::handle(ToAddon::Show { view, contribution, subject: Subject::Newer });
    assert_eq!(logged(&newer), 1);
    assert_eq!(shown(&show(VIEW)).len(), 1);
}

#[test]
fn who_is_left_hears_it_once_and_with_the_last_view() {
    let left = |app: &mut TestApp<Leaves>| app.addon(|own| own.left.get());
    let mut app = TestApp::<Leaves>::new();
    app.place(&Place::Quick, Subject::None).click("Open it");
    assert!(app.place(&Place::Quick, Subject::None).sees("Open"));
    app.leaves(&Place::PlayerDetails);
    assert_eq!(left(&mut app), 0, "another place");
    app.leaves(&Place::Quick);
    assert_eq!(left(&mut app), 1, "once for both views of it");
    assert!(app.place(&Place::Quick, Subject::None).sees("Open it"), "it starts anew");
}

/// Regression: a page that was opened again and again left a reader behind each time, and all of them
/// were gone through with the next change.
#[test]
fn a_view_that_is_gone_reads_nothing() {
    begin();
    for view in 1..=3 {
        show(ViewId(view));
        assert_eq!(run::readers(), (1, 2), "one view, which read two values");
        run::handle(ToAddon::Hide(ViewId(view)));
    }
    assert_eq!(run::readers(), (0, 0));
}

/// Regression: a change went through what every view and memo had read, once for each of its readers.
/// Now they stand beside what they read, and have to go from there too.
#[test]
fn a_change_reaches_every_memo_that_read_the_value_and_none_that_is_gone() {
    #[component]
    struct Score {
        tick: Binding<u32>,
        twice: Memo<u32>,
    }
    impl Component for Score {
        fn view(&self) -> View {
            text(self.twice.get(|| self.tick.get() * 2).to_string())
        }
    }
    struct Scores {
        count: State<u32>,
        tick: State<u32>,
    }
    impl Default for Scores {
        fn default() -> Self {
            Self { count: State::new(50), tick: State::new(1) }
        }
    }
    impl Addon for Scores {
        fn setup(app: &mut Setup<Self>) {
            app.page("count", "Count", |own: &Self| {
                column((0..own.count.get()).map(|id| Score::new(&own.tick).id(id)))
            });
        }
    }
    program::begin::<Scores>("scores", std::rc::Rc::new(|question| question.unanswered()));
    let words = |answers: &[FromAddon]| shown(answers).pop().map(|(_, words)| words);
    assert_eq!(words(&show(VIEW)), Some(vec!["2".to_owned(); 50]));
    // The view reads the count and each memo, and each memo reads the tick.
    assert_eq!(run::readers(), (51, 52));
    inject::<Scores>().tick.set(4);
    assert_eq!(words(&run::go_on()), Some(vec!["8".to_owned(); 50]));
    assert_eq!(run::readers(), (51, 52));
    inject::<Scores>().count.set(3);
    assert_eq!(words(&run::go_on()), Some(vec!["8".to_owned(); 3]));
    assert_eq!(run::readers(), (4, 5));
}

/// Regression: the rows that were asked of a list stayed in the view when the list was gone, for each
/// search the user ever made.
#[test]
fn the_rows_of_a_list_that_is_gone_are_forgotten() {
    #[component]
    struct Results;
    impl Component for Results {
        fn view(&self) -> View {
            list(300, 20.0, |at| text(at.to_string()))
        }
    }
    #[derive(Default)]
    struct Search {
        words: State<u32>,
    }
    impl Addon for Search {
        fn setup(app: &mut Setup<Self>) {
            app.page("count", "Count", |own: &Self| {
                column(Results::new().id(own.words.get())).into_view()
            });
        }
    }
    program::begin::<Search>("search", std::rc::Rc::new(|question| question.unanswered()));
    let mut answers = show(VIEW);
    for search in 1..=3 {
        let [(revision, words)] = &shown(&answers)[..] else { panic!("{answers:?}") };
        assert_eq!(words[0], "0", "a new list begins at its first row");
        let value = Value::Range { first: 100, count: 40 };
        let act = ToAddon::Act { view: VIEW, revision: *revision, action: 0, value };
        assert_eq!(shown(&run::handle(act))[0].1[0], "100");
        assert_eq!(run::ranges(), 1);
        inject::<Search>().words.set(search);
        answers = run::go_on();
    }
    assert_eq!(run::ranges(), 0);
}

/// Regression: a list that was made and left out of the view kept its rows, although the app had
/// forgotten it.
#[test]
fn the_rows_of_a_list_that_is_not_sent_are_forgotten() {
    #[derive(Default)]
    struct Scores {
        is_hidden: State<bool>,
    }
    impl Addon for Scores {
        fn setup(app: &mut Setup<Self>) {
            app.page("count", "Count", |own: &Self| {
                let scores = list(300, 20.0, |at| text(at.to_string()));
                column((!own.is_hidden.get()).then_some(scores))
            });
        }
    }
    program::begin::<Scores>("scores", std::rc::Rc::new(|question| question.unanswered()));
    let [(revision, _)] = shown(&show(VIEW))[..] else { panic!("nothing is shown") };
    let value = Value::Range { first: 100, count: 40 };
    run::handle(ToAddon::Act { view: VIEW, revision, action: 0, value });
    assert_eq!(run::ranges(), 1);
    inject::<Scores>().is_hidden.set(true);
    run::go_on();
    assert_eq!(run::ranges(), 0);
}

/// Regression: a component that was handed on had the whole name of where it was made put behind that of
/// where it was shown. In each other that doubled the name every time, up to megabytes.
#[test]
fn a_name_grows_with_the_components_around_it_and_no_faster() {
    #[component]
    struct Frame {
        content: View,
    }
    impl Component for Frame {
        fn view(&self) -> View {
            column(&self.content)
        }
    }
    #[component]
    struct Level {
        levels_below: u32,
    }
    impl Component for Level {
        fn view(&self) -> View {
            match self.levels_below.checked_sub(1) {
                Some(below) => Frame::new(Self::new(below)).into_view(),
                None => text("End"),
            }
        }
    }
    let longest = |levels: u32| {
        let mut longest = 0;
        let mut shown = TestApp::component(Level::new(levels));
        shown.outside(|app| longest = app.addon(|_| run::longest_name()));
        longest
    };
    let [few, many] = [6, 12].map(longest);
    assert!(few < many && many < 3 * few, "{few} for 6 levels and {many} for 12");
}
