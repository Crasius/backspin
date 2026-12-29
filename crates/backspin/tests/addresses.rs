//! Where a request may go: a host the add-on names, or the address the user entered.

#![expect(clippy::unused_self, reason = "a handler is a method of the add-on")]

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
