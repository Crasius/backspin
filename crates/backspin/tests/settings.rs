//! Settings an earlier version of the add-on saved, and errors a test must not pass over.
#![expect(
    clippy::unused_self,
    reason = "a method of an add-on takes `&self`, whether it needs it or not"
)]

use backspin::contract::message::Level;
use backspin::prelude::*;
use backspin::test::TestApp;

/// What the version before had.
#[derive(Settings)]
struct Before {
    weeks: String,
    #[setting(default = true)]
    show_chart: bool,
    pace: String,
}

#[derive(Settings)]
struct Prefs {
    #[setting(default = 4)]
    weeks: u32,
    #[setting(default = true)]
    show_chart: bool,
    pace: Pace,
}

#[derive(Choices, Clone, Copy, Debug, Default, PartialEq)]
enum Pace {
    #[default]
    Slow,
    Fast,
}

#[derive(Default)]
struct Runs;

impl Addon for Runs {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.page("runs", "Runs", Self::page);
        app.command("Tag", Self::tag);
    }
}

impl Runs {
    fn page(&self) -> View {
        let own = settings::<Prefs>();
        text(format!("{} {} {:?}", own.weeks, own.show_chart, own.pace)).into_view()
    }

    fn tag(&self) -> Result {
        bail!("There is nothing to tag")
    }
}

#[test]
fn a_setting_that_no_longer_fits_falls_back_alone_and_the_log_names_it() {
    let mut app = TestApp::<Runs>::new();
    app.settings(&Before { weeks: "9".into(), show_chart: false, pace: "Fast".into() });
    assert!(app.page("runs").sees("4 false Fast"));
    let warnings: Vec<_> = app.logged().iter().filter(|own| own.0 == Level::Warning).collect();
    let [(_, only)] = warnings[..] else { panic!("one line, said once: {warnings:?}") };
    assert!(
        only.starts_with("`weeks` is a setting that holds a whole number, but \"9\" was saved")
    );
    assert!(only.contains("it is 4 again"), "{only}");
}

#[test]
#[should_panic(expected = "(`app.failed()`): There is nothing to tag")]
fn a_test_that_ends_with_an_error_nobody_looked_at_is_red() {
    TestApp::<Runs>::new().pick("Tag", []);
}
