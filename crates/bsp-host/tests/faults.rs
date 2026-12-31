//! What a bad add-on can do to the host and to the others: nothing. Each test runs a module of a
//! few lines that shows a view and, at a click, does the one thing it is there for.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod support;

use std::time::Duration;

use backspin_contract::link::{About, Cause, Condition, FromHost, ToHost, Who};
use backspin_contract::message::{FromAddon, Level, ViewId};
use backspin_contract::place::Content;
use backspin_contract::view::Value;
use bsp_host::{Host, Seams};
use bsp_wasm::{Engine, Limits};
use support::module::{Module, page, showing};
use support::{App, Place};

fn started(place: &Place, limits: Limits, size: usize, act: &str) -> (Host, App) {
    place.package("bad", &showing(size, act), Some(page()));
    let host = place.host(limits, Seams::default());
    let app = place.app(Who::App);
    app.switch("bad", true);
    app.show(1, "bad", "page", About::None);
    (host, app)
}

fn click(app: &App, revision: u64) {
    let (view, value) = (ViewId(1), Value::None);
    app.send(ToHost::Act { view, revision, action: 0, value, cause: Cause::User });
}

/// The words of its end, after a click on what `revision` shows.
fn stops(app: &App, revision: u64) -> Condition {
    click(app, revision);
    app.until(|notice| matches!(notice, FromHost::Resting(ViewId(1))).then_some(()));
    let ended = |own: &Condition| matches!(own, Condition::Stopped(_) | Condition::Paused(_));
    app.state("bad", |own| ended(&own.condition)).condition
}

/// Its view is there again after each end by itself, until the third: then the user decides.
fn is_caught(place: &Place, limits: Limits, act: &str, why: &str) {
    let (_host, app) = started(place, limits, 1, act);
    for _ in 0..2 {
        let (revision, content) = app.shown(1);
        assert!(matches!(content, Content::View(_)));
        let Condition::Stopped(said) = stops(&app, revision) else { panic!("it goes on") };
        assert!(said.contains(why), "{said}");
    }
    let (revision, _) = app.shown(1);
    assert!(matches!(stops(&app, revision), Condition::Paused(_)));

    app.switch("bad", true);
    app.shown(1);
}

#[test]
fn an_add_on_that_traps_starts_again_and_waits_for_the_user_after_the_third_time() {
    is_caught(&Place::new("trap"), Limits::default(), "unreachable", "unreachable");
}

/// Its author read "wasm trap: out of bounds memory access" before.
#[test]
fn a_function_that_calls_itself_without_an_end_is_named() {
    let act = "(call $_ZN5coach5Coach6thread17h0123456789abcdefE)";
    let why = "its stack is full, because `coach::Coach::thread` called itself 17 times";
    is_caught(&Place::new("deep"), Limits::default(), act, why);
}

#[test]
fn a_call_without_an_end_is_ended() {
    let limits = Limits { work: Duration::from_millis(100), ..Limits::default() };
    is_caught(&Place::new("hang"), limits, "(loop (br 0))", "without an end");
}

#[test]
fn an_add_on_gets_no_more_memory_than_its_limit() {
    let limits = Limits { memory: 8 << 20, ..Limits::default() };
    let act = "(loop (br_if 0 (i32.ne (memory.grow (i32.const 16)) (i32.const -1)))) unreachable";
    is_caught(&Place::new("leak"), limits, act, "unreachable");
}

#[test]
fn a_click_on_what_an_earlier_start_drew_does_nothing() {
    let place = Place::new("old-click");
    let (_host, app) = started(&place, Limits::default(), 1, "");
    let (before, _) = app.shown(1);
    app.switch("bad", false);
    app.switch("bad", true);
    let (now, _) = app.shown(1);
    assert_ne!(before, now);

    click(&app, before);
    app.show(2, "bad", "page", About::None);

    // Whatever the old click did would have come before the second view.
    let next = |app: &App| {
        app.until(|notice| match notice {
            FromHost::Shown { view, .. } => Some(Ok(view)),
            FromHost::Failed { what, .. } => Some(Err(what)),
            _ => None,
        })
    };
    assert_eq!(next(&app), Err("pick".to_owned()), "the user hears that it did nothing");
    assert_eq!(next(&app), Ok(ViewId(2)));
}

#[test]
fn a_flood_costs_the_app_the_newest_of_a_view_and_the_others_nothing() {
    let place = Place::new("flood");
    let (_host, app) = started(&place, Limits::default(), 1 << 20, "");
    let (revision, _) = app.shown(1);
    // Far more than the app reads meanwhile.
    for _ in 0..200 {
        click(&app, revision);
    }

    place.app(Who::Tool).state("bad", |own| own.condition == Condition::Working);

    // Whatever the clicks showed comes before what is asked for after them.
    app.show(2, "bad", "page", About::None);
    app.shown(2);
}

#[test]
fn a_package_is_not_made_when_one_of_its_views_stops_or_writes() {
    let engine = Engine::new().unwrap();
    let made = |code: &str, answer: Vec<FromAddon>| {
        let module = Module::new(page()).on("Show", code, answer).made();
        engine.try_out(&module, &[]).map(|(setup, _)| setup).map_err(|error| error.to_string())
    };
    assert_eq!(made("", Vec::new()), Ok(page()));
    let stops = made("unreachable", Vec::new()).unwrap_err();
    assert!(stops.contains("`page`: it stopped"), "{stops}");
    let line = FromAddon::Log { level: Level::Error, text: "a view only reads".to_owned() };
    assert_eq!(made("", vec![line]), Err("`page`: a view only reads".to_owned()));
    let named = "`Glow::page` changed a `Saved` while it was being drawn.".to_owned();
    let line = FromAddon::Log { level: Level::Error, text: named.clone() };
    assert_eq!(made("", vec![line]), Err(named), "the method names the place");
}
