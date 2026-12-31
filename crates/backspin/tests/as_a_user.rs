//! A test does what a user does: a key goes to what has the keyboard, a click picks a choice, a secret is typed
//! where it is asked for. And what it cannot do it says at its own line, with what there is instead.
#![expect(
    clippy::unused_self,
    reason = "a method of an add-on takes `&self`, whether it needs it or not"
)]

use std::panic::{AssertUnwindSafe, catch_unwind};

use backspin::contract::clip::Time;
use backspin::contract::op::Op;
use backspin::contract::place::Place;
use backspin::prelude::*;
use backspin::test::{TestApp, clip, guest};

#[derive(Settings)]
struct Prefs {
    /// Address
    address: String,
    /// Token
    token: Secret,
    /// Included
    #[setting(per_game, default = true)]
    included: bool,
}

#[derive(Default)]
struct Coach {
    limit: State<u32>,
    is_loud: State<bool>,
    title: State<String>,
    is_editing: State<bool>,
    done: State<Vec<&'static str>>,
}

impl Addon for Coach {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.may_reach_entered("address", "to send clips there");
        app.may_reach("api.example.com", "to ask for tips");
        app.opens("clip");
        app.page("form", "Form", Self::form);
        app.page("clip", "Clip", Self::clip_page);
        app.page("others", "Others", Self::others);
        app.page("busy", "Busy", Self::busy);
        app.command(t!("weekday.friday"), Self::friday);
        app.command("Send", Self::send);
        app.command("Fail", Self::fail);
    }
}

impl Coach {
    fn form(&self) -> View {
        let prefs = settings::<Prefs>();
        column((
            segments(["8 MB", "25 MB"], &self.limit.among([8, 25])),
            setting("Sound", switch(self.is_loud.get()).on_change(Self::loud)),
            setting("Title", field(&self.title)),
            setting("Secret", secret_field(&prefs.token)),
            button("Keep").keeps([&prefs.token]).on_click(Self::kept),
            button("Just keep").keeps([&prefs.token]),
            (!prefs.token.is_set())
                .then(|| button("Keep once").keeps([&prefs.token]).on_click(Self::kept)),
            button("Load").on_click(Self::load),
            text(if prefs.token.is_set() { "There is a secret" } else { "No secret" }),
        ))
    }

    fn load(&self) {
        let work = async {
            let _job = jobs::start("Load");
            app::sleep(mins(5)).await
        };
        spawn(work).while_shown();
    }

    fn busy(&self) -> View {
        let inside = (
            button("Go").on_click(Self::rewind),
            setting("Loud", switch(self.is_loud.get()).on_change(Self::loud)),
        );
        column(inside).disabled("It is being sent")
    }

    fn loud(&self, is_loud: bool) {
        self.is_loud.set(is_loud);
    }

    fn kept(&self) {
        self.notes("kept");
    }

    fn notes(&self, what: &'static str) {
        self.done.update(|own| own.push(what));
    }

    /// A clip with a line for a note: space plays, `N` begins a note.
    fn clip_page(&self) -> View {
        let is_editing = self.is_editing.get();
        column((
            drawing(Drawing::new(200.0, 40.0).text(
                [4.0, 4.0],
                "Match point",
                14.0,
                Color::ON_PICTURE,
            )),
            button("Rewind").on_click(Self::rewind).on(Key::R, Self::rewind),
            is_editing.then(|| field(&self.title).named("Note").focused()),
            button("Cut").disabled_if(is_editing, "A note is open").on_click(Self::rewind),
        ))
        .on(Key::SPACE, Self::play)
        .on(Key::N, Self::begin_note)
    }

    fn rewind(&self) {
        self.notes("rewind");
    }

    fn play(&self) {
        self.notes("play");
    }

    fn begin_note(&self) {
        self.is_editing.set(true);
        self.notes("note");
    }

    fn others(&self) -> View {
        region("clip").arrange(Arrange::Tabs).into_view()
    }

    fn friday(&self) {
        self.notes("friday");
    }

    async fn send(&self) -> Result {
        http::post(&settings::<Prefs>().address).await?;
        Ok(())
    }

    fn fail(&self) -> Result {
        bail!("The disk is full")
    }
}

fn done(app: &mut TestApp<Coach>) -> Vec<&'static str> {
    app.addon(|own| {
        let all = own.done.get();
        own.done.set(Vec::new());
        all
    })
}

/// Why a test ends, and at whose line.
fn ends(test: impl FnOnce(&mut TestApp<Coach>)) -> String {
    use std::sync::{Mutex, PoisonError};
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    static SAID: Mutex<String> = Mutex::new(String::new());
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(|info| {
        let file = info.location().map_or("", |own| own.file()).replace('\\', "/");
        let file = file.rsplit('/').next().unwrap_or_default().to_owned();
        let words = info.payload_as_str().unwrap_or_default();
        *SAID.lock().unwrap_or_else(PoisonError::into_inner) = format!("{file}: {words}");
    }));
    let mut app = TestApp::<Coach>::new();
    let result = catch_unwind(AssertUnwindSafe(|| test(&mut app)));
    std::panic::set_hook(before);
    assert!(result.is_err(), "the test went on");
    SAID.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

#[test]
fn a_click_picks_a_choice_and_turns_a_switch() {
    let mut app = TestApp::<Coach>::new();
    let mut page = app.page("form");
    page.click("25 MB").set("Sound", true).types_in("Title", "Ace");
    page.outside(|app| {
        app.addon(|own| {
            assert_eq!(
                (own.limit.get(), own.is_loud.get(), own.title.get()),
                (25, true, "Ace".into())
            );
        });
    });
    app.addon(|own| own.limit.set(3));
    app.page("form").click("8 MB");
    assert_eq!(app.addon(|own| own.limit.get()), 8, "also where none was chosen");
}

#[test]
fn a_typed_secret_is_kept_by_its_button_alone() {
    let mut app = TestApp::<Coach>::new();
    let mut page = app.page("form");
    page.click("Keep");
    assert!(page.sees("No secret"), "nothing was typed");
    page.types_in("Secret", "hunter2");
    assert!(page.sees("No secret"), "nobody kept it yet");
    assert!(page.click("Keep").sees("There is a secret"));
    assert_eq!(done(&mut app), ["kept", "kept"]);
}

#[test]
fn a_key_goes_to_what_has_the_keyboard_and_else_to_the_page() {
    let mut app = TestApp::<Coach>::new();
    app.page("clip").presses(Key::SPACE).focuses("Rewind").presses(Key::SPACE).presses(Key::R);
    assert_eq!(done(&mut app), ["play", "rewind", "rewind"], "Space presses the button");
    // The new field takes the keyboard from the button.
    app.page("clip").presses(Key::N).presses(Key::N).presses(Key::SPACE);
    assert_eq!(done(&mut app), ["note"], "the rest is typed");
    app.page("clip").focuses("Rewind").presses(Key::N);
    assert_eq!(done(&mut app), ["note"], "the user left the field");
    let said = ends(|app| {
        app.page("clip").presses(Key::X);
    });
    assert!(
        said.starts_with("as_a_user.rs: nothing hears the key X: nothing has the keyboard"),
        "{said}"
    );
}

#[test]
fn what_is_not_there_is_said_at_the_line_of_the_test_with_what_is() {
    let says = |test: fn(&mut TestApp<Coach>), words: &str| {
        let said = ends(test);
        assert_eq!(said, format!("as_a_user.rs: {words}"));
    };
    says(
        |app| _ = app.page("clip").click("Play"),
        "nothing called `Play` can be clicked; there is `Rewind` and `Cut`",
    );
    says(
        |app| _ = app.page("clip").by_hand("Rewind", Drag),
        "nothing called `Rewind` can be dragged, and nothing else here is it either",
    );
    says(
        |app| _ = app.page("form").types_in("Name", "Ace"),
        "no field is called `Name`; there is `Title` and `Secret`",
    );
    says(
        |app| _ = app.page("cilp"),
        "`setup` adds nothing called `cilp` to Page; there is `Form`, `Clip`, `Others` and `Busy`",
    );
    says(
        |app| app.pick("Sned", []),
        "`setup` adds nothing called `Sned` to pick; there is `Friday`, `Send` and `Fail`",
    );
    says(
        |app| app.has_guests("clipp", []),
        "`setup` opens no region `clipp`: `app.opens(\"clipp\")`; there is `test/clip`",
    );
}

#[test]
fn others_are_seen_by_their_tabs_and_drawn_words_by_themselves() {
    let mut app = TestApp::<Coach>::new();
    app.has_guests("clip", [guest("Build tips", "Tips")]);
    assert!(!app.page("others").sees("Tips"), "one alone has no tab");
    app.has_guests("clip", [guest("Build tips", "Tips"), guest("Notes", "")]);
    assert_eq!(app.page("others").text(), "Tips\nNotes");
    assert!(app.page("clip").sees("Match point"));
}

#[test]
fn what_setup_adds_is_found_in_the_language_of_the_user_too() {
    let mut app = TestApp::<Coach>::new();
    app.speaks("de");
    app.pick("Freitag", []);
    app.pick("Friday", []);
    assert_eq!(done(&mut app), ["friday", "friday"]);
}

#[test]
fn an_address_without_encryption_leads_home_alone() {
    let sends = |address: &str| {
        let mut app = TestApp::<Coach>::new();
        app.settings(&Prefs { address: address.into(), ..Prefs::default() });
        app.answer_http(200, "ok");
        app.pick("Send", []);
        app.failed().is_empty()
    };
    for home in
        ["http://nas.local/x", "http://192.168.0.4:8080", "http://nas/x", "https://a.example.com"]
    {
        assert!(sends(home), "{home}");
    }
    for elsewhere in ["http://share.example.com/upload", "http://203.0.113.7/x"] {
        assert!(!sends(elsewhere), "{elsewhere}");
    }
}

#[test]
fn a_game_has_settings_of_its_own() {
    let mut app = TestApp::<Coach>::new();
    app.settings_for("cs2", &Prefs { included: false, ..Prefs::default() });
    let is_in = |game: &'static str| move |_: &Coach| settings_for::<Prefs>(game).included;
    assert_eq!((app.addon(is_in("cs2")), app.addon(is_in("valorant"))), (false, true));
}

/// A dialog whose button starts something that ends with the dialog.
#[derive(Default)]
struct Film {
    work: State<Task>,
}

impl Component for Film {
    fn view(&self) -> View {
        column((button("Make").on_click(Self::make), button("Stop").on_click(Self::stop)))
            .on(Key::M, Self::make)
    }
}

impl Film {
    fn make(&self) {
        let work = spawn(async {
            let _job = jobs::start("Make the film");
            app::sleep(mins(5)).await
        });
        self.work.set(work.while_shown());
    }

    fn stop(&self) {
        self.work.get().stop();
    }
}

impl Sheet for Film {}

#[test]
fn work_ends_with_the_dialog_that_started_it_and_with_its_button() {
    let mut app = TestApp::<Coach>::new();
    let open = |app: &mut TestApp<Coach>| {
        app.addon(|_| sheet::open("Film", Film::default()));
        app.sheet().click("Make");
    };
    open(&mut app);
    assert_eq!(app.sheet().app().jobs(), ["Make the film"]);
    app.sheet().click("Stop");
    assert!(app.jobs().is_empty(), "the button ends it");
    app.sheet().click("Make");
    app.close_sheet();
    assert!(app.jobs().is_empty(), "and so does the end of the dialog");
}

/// A dialog whose first step has the button of the dialog itself, and makes room once that was clicked.
#[derive(Default)]
struct Sending {
    is_sending: State<bool>,
}

#[component]
struct Step;

impl Component for Step {
    fn view(&self) -> View {
        button("Send").on_click(Sending::send)
    }
}

impl Component for Sending {
    fn view(&self) -> View {
        if self.is_sending.get() { text("On its way") } else { Step::new().into_view() }
    }
}

impl Sending {
    fn send(&self) {
        self.is_sending.set(true);
        let work = async {
            app::sleep(secs(5)).await?;
            sheet::close();
            Ok(())
        };
        spawn(work).while_shown();
    }
}

impl Sheet for Sending {}

/// Regression: such work ended with the step whose button had started it, and could not close the dialog.
#[test]
fn work_of_a_dialog_outlives_the_step_that_started_it_and_closes_the_dialog() {
    let mut app = TestApp::<Coach>::new();
    app.addon(|_| sheet::open("Send", Sending::default()));
    assert!(app.sheet().click("Send").sees("On its way"));
    let is_open = |app: &TestApp<Coach>| app.holds(|op| matches!(op, Op::Sheet { .. }));
    app.passes(secs(4));
    assert!(is_open(&app), "it goes on without the step");
    app.passes(secs(1));
    assert!(!is_open(&app), "it is sent");
}

/// Regression: what a page without components started went on when the user had left it.
#[test]
fn work_of_a_page_ends_when_the_user_leaves_it() {
    let mut app = TestApp::<Coach>::new();
    app.page("form").click("Load");
    assert_eq!(app.jobs(), ["Load"]);
    app.leaves(&Place::Page);
    assert!(app.jobs().is_empty(), "nobody waits for it");
}

/// Regression: a test could use what was disabled with what it lies in, which nobody can in the app.
#[test]
fn what_lies_in_something_disabled_cannot_be_used() {
    let tries: [fn(&mut TestApp<Coach>); 4] = [
        |app| _ = app.page("busy").click("Go"),
        |app| _ = app.page("busy").by_hand("Go", Click),
        |app| _ = app.page("busy").focuses("Go"),
        |app| _ = app.page("busy").set("Loud", true),
    ];
    for (at, attempt) in tries.into_iter().enumerate() {
        let said = ends(attempt);
        assert!(said.contains("is disabled: It is being sent"), "{at}: {said}");
    }
    let said = ends(|app| _ = app.page("busy").focuses("Stay"));
    assert!(said.contains("nothing called `Stay` is there for the keyboard"), "{said}");
}

/// Regression: a button that does nothing but keep a secret could not be clicked in a test, nor one that is
/// gone once there is a secret.
#[test]
fn a_button_that_only_keeps_a_secret_or_goes_with_it_can_be_clicked() {
    for (name, told) in [("Just keep", &[][..]), ("Keep once", &["kept"])] {
        let mut app = TestApp::<Coach>::new();
        let mut page = app.page("form");
        page.types_in("Secret", "two\nlines").click("Just keep");
        assert!(page.sees("No secret"), "the app keeps no such secret");
        page.types_in("Secret", "hunter2");
        assert!(page.click(name).sees("There is a secret"));
        assert_eq!(done(&mut app), told);
    }
}

/// Only a page hears its keys while nothing has the keyboard: a dialog names its own in `keys`.
#[test]
fn a_dialog_hears_no_key_of_its_view_that_nothing_has_the_keyboard_for() {
    let said = ends(|app| {
        app.addon(|_| sheet::open("Film", Film::default()));
        app.sheet().presses(Key::M);
    });
    assert!(said.contains("only a page hears keys then"), "{said}");
}

/// What tells which one was picked, without a handler of its own.
#[component]
struct PickOne {
    names: Vec<String>,
    on_pick: Output<usize>,
}

impl Component for PickOne {
    fn view(&self) -> View {
        let one = |(at, name): (usize, &String)| button(name).on_click(self.on_pick.tells(at));
        row(self.names.iter().enumerate().map(one))
    }
}

#[test]
fn an_output_tells_a_value_from_a_click() {
    let picked = backspin::test::Received::default();
    let mut own = TestApp::component(PickOne::new(["Ace", "Clutch"]).on_pick(&picked));
    own.click("Clutch");
    assert_eq!(picked.all(), [1]);
}

#[test]
fn a_week_begins_at_its_first_midnight_and_ends_before_the_next() {
    let mut app = TestApp::<Coach>::new();
    app.ahead_of_utc(60);
    // Wednesday, 30 December 2026, 12:00 at home.
    let noon = Time(1_798_628_400_000);
    app.now(noon);
    let made = |app: &mut TestApp<Coach>, title: &str, created: Time| {
        app.clip(Clip { title: title.into(), created, ..clip("cs2") });
    };
    let start = app.addon(|_| app::now().day().week(Weekday::Monday).start());
    assert_eq!(start, Time(1_798_412_400_000), "Monday, 28 December, 0:00 at home");
    made(&mut app, "first of the week", start);
    made(&mut app, "last of the one before", Time(start.0 - 1));
    let titles = |app: &mut TestApp<Coach>, first: Weekday, before: bool| {
        app.addon(|_| {
            let week = app::now().day().week(first);
            let all = if before {
                clips::find().since(week.plus(-7).start()).before(week.start())
            } else {
                clips::find().since(week.start())
            };
            all.all().into_iter().map(|own| own.title).collect::<Vec<_>>()
        })
    };
    assert_eq!(titles(&mut app, Weekday::Monday, false), ["first of the week"]);
    assert_eq!(titles(&mut app, Weekday::Monday, true), ["last of the one before"]);
    assert_eq!(titles(&mut app, Weekday::Sunday, false).len(), 2);
}

#[test]
fn a_message_only_looks_at_its_values() {
    let (time, own) = (String::from("20:14"), clip("cs2"));
    let said = t!("time.at", day = own.game, clock = time);
    assert_eq!(
        (said, own.game, time),
        (t!("time.at", day = "cs2", clock = "20:14"), "cs2".into(), "20:14".into())
    );
}

#[test]
fn a_copy_is_made_of_a_clip_or_its_id_and_shows_how_far_it_is_in_two_places() {
    let mut app = TestApp::<Coach>::new();
    let id = app.clip(clip("cs2"));
    let own = app.clip_now(id);
    let part: State<f32> = State::default();
    app.addon(|_| {
        spawn(async move {
            let job = jobs::start("Copy");
            media::portable(id).progress((&job, &part)).await?;
            media::portable(&own).await?;
            Ok(())
        });
    });
    let copies = app
        .did()
        .iter()
        .filter(|op| matches!(op, Op::Media(own) if format!("{own:?}").starts_with("Portable")));
    assert_eq!(copies.count(), 2);
}

/// Regression: what went wrong before a test failed was said nowhere, though it often is the reason.
#[test]
fn a_test_can_look_at_what_the_user_was_told() {
    let mut app = TestApp::<Coach>::new();
    app.pick("Fail", []);
    assert_eq!(app.failed(), ["The disk is full"]);
}
