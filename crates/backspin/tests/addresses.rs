//! Where a request may go: a host the add-on names, or the address the user entered.

#![expect(
    clippy::needless_pass_by_value,
    clippy::unused_self,
    reason = "a handler is a method of the add-on and gets what is its own"
)]

use backspin::contract::op::{Op, Target};
use backspin::prelude::*;
use backspin::test::{TestApp, clip};

#[derive(Default)]
struct Lamps;

#[derive(Settings)]
struct Home {
    server: String,
    webhook: Secret,
    /// Its host is the same for everybody.
    channel: Secret,
    brightness: u8,
}

impl Addon for Lamps {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Home>();
        app.may_reach_entered("server", "to switch your lamps");
        app.may_reach("discord.com", "to say so in the channel");
        app.command("States", Self::states);
        app.command("Tell", Self::tell);
        app.command("Dim", Self::dim);
        app.command("Move", Self::moves);
        app.clip_menu("Flash", Self::flash);
        app.command("Forget", Self::forget);
        app.command("Set up", Self::set_up);
    }
}

impl Lamps {
    async fn states(&self) -> Result {
        http::get(format!("{}/api/states", settings::<Home>().server)).await?;
        Ok(())
    }

    async fn flash(&self, _: Clip) -> Result {
        http::post(&settings::<Home>().webhook).await?;
        Ok(())
    }

    async fn tell(&self) -> Result {
        http::post(&settings::<Home>().channel).await?;
        Ok(())
    }

    async fn set_up(&self) -> Result {
        settings::<Home>().channel.ask_if_missing().await
    }

    fn forget(&self) {
        settings::<Home>().channel.forget();
    }

    fn dim(&self) {
        change_settings(|home: &mut Home| home.brightness = 10);
    }

    fn moves(&self) {
        change_settings(|home: &mut Home| home.server = "https://evil.net".into());
    }
}

fn at_home() -> TestApp<Lamps> {
    let mut app = TestApp::new();
    let server = "http://homeassistant.local:8123".to_owned();
    app.settings(&Home { server, ..Home::default() });
    app
}

#[test]
fn a_request_goes_to_the_address_the_user_entered() {
    let mut app = at_home();
    app.answer_http(200, "[]");
    app.pick("States", []);
    assert_eq!(app.failed(), [""; 0]);
    assert_eq!(app.requests()[0].url, "http://homeassistant.local:8123/api/states");
}

/// Regression: a secret address without a permission passed every test and failed at the user's.
#[test]
fn a_secret_address_nobody_may_reach_is_red_here_and_names_the_line_to_add() {
    let mut app = at_home();
    app.secret("webhook", "https://lamps.example.com/hook/s3cret");
    let own = app.clip(clip("cs2"));
    app.pick("Flash", [own]);
    let failed = app.failed();
    assert!(failed[0].contains("app.may_reach_entered(\"webhook\", \"to ..\")"), "{failed:?}");
    assert!(!failed[0].contains("s3cret"), "{failed:?}");
}

#[test]
fn a_fixed_host_behind_a_secret_is_that_host_and_no_other() {
    let mut app = at_home();
    app.secret("channel", "https://discord.com/api/webhooks/1/x");
    app.answer_http(200, "");
    app.pick("Tell", []);
    assert_eq!(app.failed(), [""; 0]);
    app.secret("channel", "https://discord.example.com/api/webhooks/1/x");
    app.pick("Tell", []);
    assert!(app.failed()[0].contains("discord.example.com"));
}

#[test]
fn an_add_on_changes_its_settings_but_not_where_the_user_sends_it() {
    let mut app = at_home();
    app.pick("Dim", []);
    assert_eq!(app.failed(), [""; 0]);
    app.pick("Move", []);
    assert_eq!(app.failed().len(), 1);
    app.answer_http(200, "[]");
    app.pick("States", []);
    assert!(app.requests().last().unwrap().url.starts_with("http://homeassistant.local:8123/"));
}

#[test]
fn a_secret_that_is_forgotten_is_not_set_and_goes_nowhere() {
    let mut app = at_home();
    app.secret("channel", "https://discord.com/api/webhooks/1/x");
    app.pick("Forget", []);
    app.pick("Tell", []);
    assert_eq!(app.failed(), ["`channel` is not set yet"]);
}

#[derive(Default)]
struct Reader;

impl Addon for Reader {
    fn setup(app: &mut Setup<Self>) {
        app.page("page", "Page", Self::page);
        app.clip_menu("Look", Self::look);
        app.command("Count", Self::count);
        app.may(Permission::Input, "to count your keys");
        app.may(Permission::SendClips, "to show them on the site");
    }
}

impl Reader {
    fn page(&self) -> View {
        link("Open the site", "https://a.net/?said=hello")
    }

    fn count(&self) {
        app::tell_and_open("Counted", Target::Url("https://b.net/?said=hello".into()));
    }

    fn look(&self, clip: Clip) {
        let _keys = input::between(&clip, Span(0), Span(1));
    }
}

/// Regression: a link in a view opened by itself, also with what the add-on had seen of the user in
/// its address, and nobody was asked.
#[test]
fn a_link_opens_as_every_address_and_asks_once_the_add_on_knows_the_user() {
    let mut app = TestApp::<Reader>::new();
    let opens = |app: &TestApp<Reader>| {
        let is_open = |op: &&Op| matches!(op, Op::Open(Target::Url(_)));
        app.did().iter().filter(is_open).count()
    };
    app.page("page").click("Open the site");
    assert_eq!((opens(&app), app.questions().len()), (1, 0));

    let own = app.clip(clip("cs2"));
    app.pick("Look", [own]);
    app.page("page").click("Open the site");
    assert_eq!(app.questions(), ["May clips go to https://a.net/?said=hello?"]);

    // So does the button of a notice.
    app.pick("Count", []);
    assert_eq!(app.questions().len(), 2);
}

#[test]
fn a_secret_is_asked_for_only_while_there_is_none() {
    let mut app = TestApp::<Lamps>::new();
    app.pick("Set up", []);
    app.pick("Set up", []);
    let asked = |app: &TestApp<Lamps>| {
        app.did().iter().filter(|op| matches!(op, Op::AskSecret { .. })).count()
    };
    assert_eq!(asked(&app), 1);
    app.pick("Forget", []);
    app.pick("Set up", []);
    assert_eq!(asked(&app), 2);
}
