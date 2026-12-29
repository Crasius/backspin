//! What a bad add-on can do to the host and to the others: nothing. Each test runs a module of a
//! few lines that shows a view and, at a click, does the one thing it is there for.

mod support;

use std::time::Duration;

use backspin_contract::link::{About, Condition, FromHost, ToHost, Who};
use backspin_contract::message::{FromAddon, ViewId};
use backspin_contract::package::Setup;
use backspin_contract::place::{Content, Contribution, Place as Where};
use backspin_contract::view::{Kind, Node, TextStyle, Value};
use backspin_contract::{Blob, encode};
use bsp_host::{Host, Seams};
use bsp_wasm::Limits;
use support::module::{ASKED, Module};
use support::{App, Place};

/// A module that shows `size` bytes of text in every view, and at an `Act` runs `act` and shows
/// it again.
fn module(size: usize, act: &str) -> Vec<u8> {
    let kind = Kind::Text { text: "x".repeat(size), style: TextStyle::default() };
    let content = Blob(encode(&Content::View(Node { kind, ..Node::default() })));
    let shown = || {
        let content = content.clone();
        vec![FromAddon::Shown { view: ViewId(ASKED), revision: 1, content }]
    };
    Module::new(setup()).on("Show", "", shown()).on("Act", act, shown()).made()
}

fn setup() -> Setup {
    let contributions = vec![Contribution::new("page", Where::Page, "Page")];
    Setup { contributions, ..Setup::default() }
}

fn started(place: &Place, limits: Limits, size: usize, act: &str) -> (Host, App) {
    place.package("bad", &module(size, act), Some(setup()));
    let host = place.host(limits, Seams::default());
    let app = place.app(Who::App);
    app.switch("bad", true);
    app.show(1, "bad", "page", About::None);
    (host, app)
}

fn click(app: &App, revision: u64) {
    let (view, value) = (ViewId(1), Value::None);
    app.send(ToHost::Act { view, revision, action: 0, value });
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
    let next = app.until(|notice| match notice {
        FromHost::Shown { view, .. } => Some(view),
        _ => None,
    });
    assert_eq!(next, ViewId(2));
}

#[test]
fn an_add_on_that_floods_the_app_waits_alone() {
    let place = Place::new("flood");
    let (_host, app) = started(&place, Limits::default(), 1 << 20, "");
    let (revision, _) = app.shown(1);
    // Far more than the app reads meanwhile and than the host lets wait for it.
    for _ in 0..200 {
        click(&app, revision);
    }

    place.app(Who::Tool).state("bad", |own| own.condition == Condition::Working);

    for _ in 0..200 {
        app.shown(1);
    }
}
