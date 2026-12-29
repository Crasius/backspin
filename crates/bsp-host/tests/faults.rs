//! What a bad add-on can do to the host and to the others: nothing. Each test runs a module of a
//! few lines that shows a view and, at a click, does the one thing it is there for.

mod support;

use std::time::Duration;

use backspin_contract::link::{About, Condition, FromHost, ToHost, Who};
use backspin_contract::message::{FromAddon, ViewId};
use backspin_contract::package::Setup;
use backspin_contract::place::{Content, Contribution, Place as Where};
use backspin_contract::view::Value;
use backspin_contract::{Blob, encode};
use bsp_host::{Host, Seams};
use bsp_wasm::Limits;
use support::{App, Place};

/// Stands for the view's number in the prepared answer; the module puts the asked one there.
const ANY: ViewId = ViewId(0x7E);
/// Where the module keeps its answers, and where the host writes.
const SETUP_AT: usize = 1024;
const SHOWN_AT: usize = 65_536;

fn wat_bytes(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "\\{byte:02x}").unwrap();
        text
    })
}

/// A module that shows `size` bytes of text in every view, and at an `Act` runs `act` and shows
/// it again. It knows a message by the first letter of its name, and the view by its place in it.
fn module(size: usize, act: &str) -> Vec<u8> {
    let setup = encode(&vec![FromAddon::Setup(Box::new(setup()))]);
    let content = Blob(encode(&Content::View(backspin_contract::view::Node {
        kind: backspin_contract::view::Kind::Text {
            text: "x".repeat(size),
            style: backspin_contract::view::TextStyle::default(),
        },
        ..Default::default()
    })));
    let shown = encode(&vec![FromAddon::Shown { view: ANY, revision: 1, content }]);
    let view = shown.iter().position(|byte| u64::from(*byte) == ANY.0).unwrap();
    let pages = (SHOWN_AT + shown.len()).div_ceil(65_536) + 1;
    let room = (pages - 1) * 65_536;
    let nothing = SETUP_AT - 8;
    wat::parse_str(format!(
        r#"(module
          (memory (export "memory") {pages})
          (data (i32.const {nothing}) "\90")
          (data (i32.const {SETUP_AT}) "{setup}")
          (data (i32.const {SHOWN_AT}) "{shown}")
          (func (export "backspin_room") (param i32) (result i32) (i32.const {room}))
          (func $answer (param $at i32) (param $len i32) (result i64)
            (i64.or (i64.shl (i64.extend_i32_u (local.get $at)) (i64.const 32))
                    (i64.extend_i32_u (local.get $len))))
          (func $show (param $view i32) (result i64)
            (i32.store8 (i32.const {view_at}) (i32.load8_u (local.get $view)))
            (call $answer (i32.const {SHOWN_AT}) (i32.const {shown_len})))
          (func (export "backspin_handle") (param i32) (result i64)
            (local $kind i32)
            (local.set $kind (i32.load8_u (i32.const {letter})))
            (if (i32.eq (i32.load8_u (i32.const {room})) (i32.const 0xA5))
              (then (return (call $answer (i32.const {SETUP_AT}) (i32.const {setup_len})))))
            (if (i32.eq (local.get $kind) (i32.const 83)) ;; Show
              (then (return (call $show (i32.const {in_show})))))
            (if (i32.eq (local.get $kind) (i32.const 65)) ;; Act
              (then {act} (return (call $show (i32.const {in_act})))))
            (call $answer (i32.const {nothing}) (i32.const 1))))"#,
        setup = wat_bytes(&setup),
        shown = wat_bytes(&shown),
        view_at = SHOWN_AT + view,
        shown_len = shown.len(),
        setup_len = setup.len(),
        letter = room + 2,
        in_show = room + 12,
        in_act = room + 11,
    ))
    .unwrap()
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
