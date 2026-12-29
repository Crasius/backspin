//! The recorder at the host's pipe: what it hears goes to the game's add-on, and what add-ons want
//! recorded comes back.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod support;

use backspin_contract::link::{About, FromHost, GAME_ASK, GAME_INTERFACE, ToHost, Who};
use backspin_contract::message::{FromAddon, GameRun, RunId, Ticket, ViewId};
use backspin_contract::op::{FaultKind, Op, RecorderOp};
use backspin_contract::package::{Permission, Setup, Wish};
use backspin_contract::place::{Content, Contribution, Place as Where};
use backspin_contract::view::Value;
use backspin_contract::{Blob, encode};
use bsp_host::{Host, Seams};
use bsp_wasm::Limits;
use support::module::{ASKED, Module};
use support::{App, Place};

/// An add-on that brings a game and may record.
fn setup() -> Setup {
    let wish = |permission| Wish { permission, reason: "for the test".to_owned() };
    Setup {
        contributions: vec![Contribution::new("page", Where::Page, "Page")],
        permissions: vec![wish(Permission::Game), wish(Permission::Record)],
        provides: vec![GAME_INTERFACE.to_owned()],
        games: vec![r#"{"id":"game","name":"A game"}"#.to_owned()],
        ..Setup::default()
    }
}

fn run(id: u64, game: &str) -> GameRun {
    GameRun { id: RunId(id), game: game.to_owned(), ..GameRun::default() }
}

fn does(ticket: u64, op: RecorderOp) -> FromAddon {
    FromAddon::Do { ticket: Ticket(ticket), op: Op::Recorder(op) }
}

fn started(place: &Place, module: Module) -> (Host, App, App) {
    place.package("game", &module.made(), Some(setup()));
    let host = place.host(Limits::default(), Seams::default());
    let (app, recorder) = (place.app(Who::App), place.app(Who::Recorder));
    app.switch("game", true);
    (host, app, recorder)
}

fn hear(recorder: &App, ask: u64, game: &str) {
    recorder.send(ToHost::Heard { ask, game: game.to_owned(), data: Blob(vec![1]) });
}

#[test]
fn what_a_step_said_comes_as_one_with_the_answer() {
    assert_eq!(GAME_ASK, "ask", "the game's add-on and the host name it the same");
    let place = Place::new("heard");
    let now = |name: &str| RecorderOp::Now { name: name.to_owned(), value: Blob(vec![2]) };
    let said = vec![
        does(1, now("score")),
        does(2, RecorderOp::Moments(Vec::new())),
        FromAddon::Returned { call: ASKED, result: Ok(Blob(vec![3])) },
        does(3, now("after")),
    ];
    let module = Module::new(setup()).on("Call", "", said);
    let (_host, _app, recorder) = started(&place, module);
    recorder.send(ToHost::Running(vec![run(1, "game")]));

    hear(&recorder, 41, "game");

    let next = || {
        recorder.until(|notice| match notice {
            FromHost::Step { ops, answer, .. } => {
                Some((ops.len(), answer.map(|own| (own.ask, own.result.unwrap().0))))
            }
            _ => None,
        })
    };
    assert_eq!([next(), next()], [(2, Some((41, vec![3]))), (1, None)]);
}

#[test]
fn a_question_nobody_answers_is_answered_at_once() {
    let place = Place::new("nobody");
    let module = Module::new(setup()).on("Call", "unreachable", Vec::new());
    let (_host, app, recorder) = started(&place, module);
    let fault = |ask: u64| {
        recorder.until(|notice| match notice {
            FromHost::Step { ops, answer: Some(own), .. } if own.ask == ask => {
                assert_eq!(ops, []);
                Some(own.result.unwrap_err().kind)
            }
            _ => None,
        })
    };

    hear(&recorder, 1, "another");
    assert_eq!(fault(1), FaultKind::Missing);
    // It ends in the middle of the answer.
    hear(&recorder, 2, "game");
    assert_eq!(fault(2), FaultKind::Lost);
    recorder.until(|notice| matches!(notice, FromHost::Silent(own) if own == "game").then_some(()));
    app.switch("game", false);
    hear(&recorder, 3, "game");
    assert_eq!(fault(3), FaultKind::Missing);
}

/// A question under way when the host ends has no answer but the end of the line, which the recorder
/// asks the next host after.
#[test]
fn a_host_that_ends_leaves_a_question_open() {
    let place = Place::new("open");
    let now = RecorderOp::Now { name: "score".to_owned(), value: Blob(vec![2]) };
    let module = Module::new(setup()).on("Call", "", vec![does(1, now)]);
    let (host, _app, recorder) = started(&place, module);
    hear(&recorder, 41, "game");
    recorder.until(|notice| matches!(notice, FromHost::Step { answer: None, .. }).then_some(()));

    drop(host);

    let answers = recorder.notices.iter().filter(|notice| match notice {
        FromHost::Step { answer, .. } => answer.is_some(),
        _ => false,
    });
    assert_eq!(answers.count(), 0);
}

#[test]
fn a_recording_is_let_go_by_its_own_name_when_its_add_on_is_switched_off() {
    let place = Place::new("order");
    let content = Blob(encode(&Content::Nothing));
    let shown = FromAddon::Shown { view: ViewId(ASKED), revision: 1, content };
    let record = does(9, RecorderOp::Record { run: RunId(1), title: "Match".to_owned() });
    let module = Module::new(setup()).on("Show", "", vec![shown]).on("Act", "", vec![record]);
    let (_host, app, recorder) = started(&place, module);
    app.show(1, "game", "page", About::None);
    let (revision, _) = app.shown(1);
    app.send(ToHost::Act {
        view: ViewId(1),
        revision,
        action: 0,
        value: Value::None,
        by_itself: false,
    });

    let order = recorder.until(|notice| match notice {
        FromHost::Order { order, op: RecorderOp::Record { .. }, .. } => Some(order),
        _ => None,
    });
    recorder.send(ToHost::Began(order.clone()));
    app.switch("game", false);

    let released = recorder.until(|notice| match notice {
        FromHost::Release(own) => Some(own),
        _ => None,
    });
    assert_eq!(released, order);
}
