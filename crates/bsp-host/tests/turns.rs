//! What the host makes of the things an add-on says: which click is behind them, in which window
//! they come up, who is asked, and when the add-on rests.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod support;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use backspin_contract::clip::{ClipId, Span, Time};
use backspin_contract::link::{
    About, AddonState, Cause, Condition, FromHost, GAME_INTERFACE, SPEAKS, ShownWall, ToHost, Who,
    Whose,
};
use backspin_contract::message::{FromAddon, GameRun, Level, RunId, Ticket, ViewId, topic};
use backspin_contract::op::{ClipOp, Fault, FaultKind, MediaOp, Op, RecorderOp, SignIn, Target};
use backspin_contract::package::{Package, Permission, Setup, Wish};
use backspin_contract::place::{Content, Contribution, Place as Where};
use backspin_contract::view::{Kind, Node, TextStyle, Tone, Value};
use backspin_contract::{Blob, CONTRACT, encode};
use bsp_host::manners::Stance;
use bsp_host::{Host, MediaWork, Seams, Work};
use bsp_wasm::Limits;
use support::module::{ASKED, Module};
use support::{App, Place, write_package};

/// The one in `clip.json`.
const CLIP: u128 = 0x0a1b_2c3d_4e5f_4a6b_8c7d_9e0f_1a2b_3c4d;

fn setup() -> Setup {
    let wish = |permission| Wish { permission, reason: "for the test".to_owned() };
    Setup {
        contributions: vec![Contribution::new("page", Where::Page, "Page")],
        permissions: vec![
            wish(Permission::Game),
            wish(Permission::Record),
            wish(Permission::MakeClips),
            wish(Permission::ChangeClips),
        ],
        ..Setup::default()
    }
}

/// One that brings the game `game`.
fn reader() -> Setup {
    let games = vec![r#"{"id":"game","name":"A game"}"#.to_owned()];
    Setup { provides: vec![GAME_INTERFACE.to_owned()], games, ..setup() }
}

/// A run of the game `game`; zero for one that goes on.
fn run(id: u64, ended: i64) -> GameRun {
    GameRun { id: RunId(id), game: "game".into(), ended: Time(ended), ..GameRun::default() }
}

fn does(ticket: u64, op: Op) -> FromAddon {
    FromAddon::Do { ticket: Ticket(ticket), op }
}

fn shown() -> FromAddon {
    let content = Blob(encode(&Content::Nothing));
    FromAddon::Shown { view: ViewId(ASKED), revision: 1, content }
}

fn confirm(ticket: u64) -> FromAddon {
    let (title, text, yes) = ("Sure?".to_owned(), String::new(), "Yes".to_owned());
    does(ticket, Op::Confirm { title, text, yes, is_danger: false })
}

fn open(ticket: u64, address: &str) -> FromAddon {
    does(ticket, Op::Open(Target::Url(address.to_owned())))
}

/// Shows the page of `addon` as view 1 and clicks on it.
fn click(app: &App, addon: &str) {
    acts(app, addon, Cause::User);
}

/// The same, whoever caused it.
fn acts(app: &App, addon: &str, cause: Cause) {
    app.show(1, addon, "page", About::None);
    let (revision, _) = app.shown(1);
    app.send(ToHost::Act { view: ViewId(1), revision, action: 0, value: Value::None, cause });
}

/// What the app is asked next.
fn asked(app: &App) -> (u64, Op) {
    app.until(|notice| match notice {
        FromHost::Ask { ask, op, .. } => Some((ask, op)),
        _ => None,
    })
}

#[test]
fn a_ticket_used_twice_ends_the_add_on_and_what_it_had_open() {
    let place = Place::new("ticket");
    let record =
        |title: &str| Op::Recorder(RecorderOp::Record { run: RunId(1), title: title.to_owned() });
    let twice = vec![does(9, record("one")), does(9, record("two"))];
    let module = Module::new(setup()).on("Show", "", vec![shown()]).on("Act", "", twice);
    place.package("own", &module.made(), Some(setup()));
    let _host = place.host(Limits::default(), Seams::default());
    let (app, recorder) = (place.app(Who::App), place.app(Who::Recorder));
    app.switch("own", true);

    click(&app, "own");

    let mut orders = Vec::new();
    let released = recorder.until(|notice| match notice {
        FromHost::Order { order, .. } => {
            orders.push(order);
            None
        }
        FromHost::Release(order) => Some(order),
        _ => None,
    });
    assert_eq!(orders, [released]);
    let ended = app.state("own", |own| matches!(own.condition, Condition::Stopped(_)));
    let Condition::Stopped(why) = ended.condition else { return };
    assert!(why.contains("ticket 9"), "{why}");
}

#[test]
fn a_click_opens_one_thing_and_nothing_is_opened_without_one() {
    let place = Place::new("opens");
    let by_itself = vec![open(1, "https://itself.example"), shown()];
    let by_a_click =
        vec![open(2, "https://one.example"), open(3, "https://two.example"), confirm(4)];
    let module = Module::new(setup()).on("Show", "", by_itself).on("Act", "", by_a_click);
    place.package("own", &module.made(), Some(setup()));
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("own", true);

    click(&app, "own");

    let Op::Open(Target::Url(address)) = asked(&app).1 else { panic!("it opens something") };
    assert_eq!(address, "https://one.example");
    assert!(matches!(asked(&app).1, Op::Confirm { .. }));
}

#[test]
fn a_passing_pointer_opens_nothing_and_a_question_comes_up_where_it_was() {
    let place = Place::new("passing");
    let acts = vec![open(1, "https://one.example"), confirm(2)];
    let module = Module::new(setup()).on("Show", "", vec![shown()]).on("Act", "", acts);
    place.package("own", &module.made(), Some(setup()));
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("own", true);
    app.show(1, "own", "page", About::None);
    let (revision, _) = app.shown(1);

    let (view, value) = (ViewId(1), Value::None);
    app.send(ToHost::Act { view, revision, action: 0, value, cause: Cause::Page });

    assert!(matches!(asked(&app).1, Op::Confirm { .. }), "nothing was opened before it");
}

/// Regression: the middle of a drag waited for a view the add-on had no reason to show.
#[test]
fn an_add_on_that_shows_nothing_new_is_said_to_be_done_all_the_same() {
    let place = Place::new("done");
    let module = Module::new(setup()).on("Show", "", vec![shown()]).on("Act", "", Vec::new());
    place.package("own", &module.made(), Some(setup()));
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("own", true);

    click(&app, "own");

    let done = app.until(|notice| match notice {
        FromHost::Done(view) => Some(view),
        _ => None,
    });
    assert_eq!(done, ViewId(1), "by the app's own number");
}

/// Regression: what an add-on had heard of the user went out in the address of a page it opened or
/// of a sign-in, and nobody was asked.
#[test]
fn an_add_on_that_knows_the_user_asks_before_it_opens_a_page_or_a_sign_in() {
    let sign_in = Op::SignIn(SignIn {
        secret: "account".to_owned(),
        page: "https://one.example/in?said=hello".to_owned(),
        tokens: "https://one.example/token".to_owned(),
        ends: "https://one.example/out".to_owned(),
        ..SignIn::default()
    });
    let page = Op::Open(Target::Url("https://one.example/?said=hello".to_owned()));
    for (name, op) in [("knows-page", page), ("knows-sign-in", sign_in)] {
        let place = Place::new(name);
        let wish = |permission| Wish { permission, reason: "for the test".to_owned() };
        let permissions =
            vec![wish(Permission::Internet("one.example".to_owned())), wish(Permission::SendClips)];
        let own = Setup { permissions, ..setup() };
        let module = Module::new(own.clone()).on("Show", "", vec![shown()]);
        let module = module.on("Act", "", vec![does(1, op)]).made();
        place.package("own", &module, Some(own));
        let data = place.paths.addon_data_dir("own");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("knows-user"), "").unwrap();
        let _host = place.host(Limits::default(), Seams::default());
        let app = place.app(Who::App);
        app.switch("own", true);

        click(&app, "own");

        let ask = app.until(|notice| match notice {
            FromHost::AskToSend { ask, to, knows_user, .. } => {
                assert_eq!((to.as_str(), knows_user), ("one.example", true));
                Some(ask)
            }
            FromHost::Ask { op, .. } => panic!("nobody was asked: {op:?}"),
            _ => None,
        });
        app.answer(ask, encode(&true));
        let Op::Open(Target::Url(address)) = asked(&app).1 else { panic!("it opens the page") };
        assert!(address.starts_with("https://one.example/"), "{address}");
    }
}

/// An add-on that knows something of the user, switched on in the window it gives back. A click has
/// it say "Done" with a button to one address, and any change the same with one to another, by
/// itself.
fn notices(place: &Place) -> (Host, App) {
    let wish = |permission| Wish { permission, reason: "for the test".to_owned() };
    let own = Setup { permissions: vec![wish(Permission::SendClips)], ..setup() };
    let notice = |host: &str| Op::Tell {
        text: "Done".to_owned(),
        tone: Tone::Good,
        opens: Some(Target::Url(format!("https://{host}/?said=hello"))),
        asks_again: false,
    };
    let module = Module::new(own.clone()).on("Show", "", vec![shown()]);
    let module = module.on("Act", "", vec![does(1, notice("one.example"))]);
    let module = module.on("Changed", "", vec![does(2, notice("two.example"))]);
    let done = FromAddon::Log { level: Level::Info, text: "done".to_owned() };
    place.package("own", &module.on("Done", "", vec![done]).made(), Some(own));
    let data = place.paths.addon_data_dir("own");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("knows-user"), "").unwrap();
    let host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("own", true);
    (host, app)
}

/// What comes up next in the window: a question about a host, or the notice.
fn comes_up(app: &App) -> (u64, String) {
    app.until(|notice| match notice {
        FromHost::AskToSend { ask, to, .. } => Some((ask, format!("{to}?"))),
        FromHost::Ask { ask, op: Op::Tell { text, opens, .. }, .. } => {
            Some((ask, if opens.is_some() { format!("{text}, with a button") } else { text }))
        }
        _ => None,
    })
}

/// Regressions: the button of a notice opened an address of an add-on that knows the user, and
/// nobody was asked; and after a no an add-on brought the next question up by itself, as often as
/// it liked. After a no the notice says its words and has no button.
#[test]
fn after_a_no_only_a_click_brings_up_the_next_question() {
    let place = Place::new("knows-notice");
    let (_host, app) = notices(&place);
    let tool = place.app(Who::Tool);
    tool.state("own", |own| own.is_on);
    let shows = |notice: &str| {
        let (ask, what) = comes_up(&app);
        assert_eq!(what, notice);
        app.answer(ask, encode(&()));
        // The answer goes to a thread that waits for it. Until the add-on has it too, its number is
        // taken, and it would use it a second time.
        tool.until(|notice| matches!(notice, FromHost::Log { .. }).then_some(()));
    };

    click(&app, "own");
    let (ask, what) = comes_up(&app);
    assert_eq!(what, "one.example?");
    let no = Fault { kind: FaultKind::Declined, text: "No".to_owned() };
    app.send(ToHost::Answer { ask, result: Err(no) });
    shows("Done");

    // It does something by itself.
    app.send(ToHost::Language("en".to_owned()));
    shows("Done");

    click(&app, "own");
    let (ask, what) = comes_up(&app);
    assert_eq!(what, "one.example?");
    app.answer(ask, encode(&true));
    shows("Done, with a button");

    app.send(ToHost::Language("en".to_owned()));
    assert_eq!(comes_up(&app).1, "two.example?", "their last word was a yes");
}

#[test]
fn a_window_that_closes_with_a_question_is_no_no() {
    let place = Place::new("knows-closed");
    let (_host, app) = notices(&place);
    let other = place.app(Who::App);
    other.state("own", |own| own.is_on);
    // A view that stays: an add-on nothing of which is open rests, and hears of no language then.
    other.show(1, "own", "page", About::None);
    other.shown(1);

    click(&app, "own");
    assert_eq!(comes_up(&app).1, "one.example?");
    drop(app);
    let (ask, what) = comes_up(&other);
    assert_eq!(what, "Done");
    other.answer(ask, encode(&()));

    other.send(ToHost::Language("en".to_owned()));
    assert_eq!(comes_up(&other).1, "two.example?");
}

#[test]
fn a_question_comes_up_where_the_click_was() {
    let place = Place::new("window");
    let module = Module::new(setup()).on("Show", "", vec![shown()]).on("Act", "", vec![confirm(1)]);
    place.package("own", &module.made(), Some(setup()));
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("own", true);
    let newer = place.app(Who::App);
    newer.state("own", |own| own.is_on);

    click(&app, "own");

    assert!(matches!(asked(&app).1, Op::Confirm { .. }));
}

#[test]
fn an_order_never_passes_what_was_said_before_it() {
    let place = Place::new("facts-first");
    let now = |value| RecorderOp::Now { name: "score".to_owned(), value: Blob(vec![value]) };
    let said = [now(1), RecorderOp::Record { run: RunId(1), title: "Match".to_owned() }, now(2)];
    let said = (1..).zip(said).map(|(ticket, op)| does(ticket, Op::Recorder(op))).collect();
    let module = Module::new(setup()).on("Show", "", vec![shown()]).on("Act", "", said);
    place.package("own", &module.made(), Some(setup()));
    let _host = place.host(Limits::default(), Seams::default());
    let (app, recorder) = (place.app(Who::App), place.app(Who::Recorder));
    app.switch("own", true);

    click(&app, "own");

    let next = || {
        recorder.until(|notice| match notice {
            FromHost::Step { ops, .. } => match ops.as_slice() {
                [RecorderOp::Now { value, .. }] => Some(value.0[0].to_string()),
                _ => None,
            },
            FromHost::Order { .. } => Some("order".to_owned()),
            _ => None,
        })
    };
    assert_eq!([next(), next(), next()], ["1", "order", "2"]);
}

/// One that answers every question of a game with `answer`.
fn answers(setup: &Setup, answer: u8) -> Vec<u8> {
    let said = vec![FromAddon::Returned { call: ASKED, result: Ok(Blob(vec![answer])) }];
    Module::new(setup.clone()).on("Call", "", said).made()
}

fn stranger(place: &Place, id: &str, module: &[u8], setup: Setup) {
    write_package(&place.paths.user_packages_dir().join(id), id, module, setup);
}

#[test]
fn a_strangers_add_on_reads_its_own_game_and_never_one_of_ours() {
    let place = Place::new("reader");
    let both = [reader().games.remove(0), r#"{"id":"theirs","name":"Theirs"}"#.to_owned()];
    let theirs = || Setup { games: both.to_vec(), ..reader() };
    place.package("game", &answers(&reader(), 1), Some(reader()));
    let silent = Setup { permissions: Vec::new(), ..theirs() };
    stranger(&place, "a-without-the-permission", &answers(&silent, 2), silent.clone());
    stranger(&place, "later", &answers(&theirs(), 3), theirs());
    stranger(&place, "sooner", &answers(&theirs(), 4), theirs());
    let _host = place.host(Limits::default(), Seams::default());
    let (app, recorder) = (place.app(Who::App), place.app(Who::Recorder));
    let reads = |ask: u64, game: &str| {
        let (game, data) = (game.to_owned(), Blob::default());
        recorder.send(ToHost::Heard { ask, game, data });
        recorder.until(|notice| match notice {
            FromHost::Step { answer: Some(own), .. } if own.ask == ask => {
                Some(own.result.map(|own| own.0).map_err(|fault| fault.kind))
            }
            _ => None,
        })
    };
    app.switch("a-without-the-permission", true);
    app.switch("sooner", true);
    // The clock counts in milliseconds, and the second is a switch later.
    app.switch("later", true);
    app.switch("game", true);
    assert_eq!(reads(1, "game"), Ok(vec![1]));
    assert_eq!(reads(2, "theirs"), Ok(vec![4]));
    // What our game says may hold a session of the user: with ours off nobody hears it.
    app.switch("game", false);
    assert_eq!(reads(3, "game"), Err(FaultKind::Missing));
}

#[test]
fn an_interface_of_backspin_is_answered_by_our_own_add_ons_alone() {
    let place = Place::new("interface");
    let provides = |name: &str| Setup { provides: vec![name.to_owned()], ..setup() };
    stranger(&place, "tags", &answers(&setup(), 1), provides("backspin.tags/1"));
    stranger(&place, "own", &answers(&setup(), 1), provides("tags.own/1"));
    let needs = |name: &str| Setup { needs: vec![name.to_owned()], ..setup() };
    place.package("needs-ours", &answers(&setup(), 1), Some(needs("backspin.tags/1")));
    place.package("needs-theirs", &answers(&setup(), 1), Some(needs("tags.own/1")));
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    for id in ["tags", "own", "needs-ours"] {
        app.switch(id, true);
    }
    app.send(ToHost::Switch { addon: "needs-theirs".to_owned(), is_on: true });
    let states = app.until(|notice| match notice {
        FromHost::Addons(own) => {
            own.iter().any(|own| own.package.id == "needs-theirs" && own.is_on).then_some(own)
        }
        _ => None,
    });
    let cannot = |id: &str| {
        let own = states.iter().find(|own| own.package.id == id).unwrap();
        matches!(own.condition, Condition::Cannot(_))
    };
    assert_eq!((cannot("needs-ours"), cannot("needs-theirs")), (true, false));
}

#[test]
fn an_add_on_nobody_looks_at_rests_once_nothing_of_it_is_open() {
    let place = Place::new("rests");
    let module = Module::new(setup()).on("Show", "", vec![shown()]).on("Act", "", vec![confirm(1)]);
    place.package("own", &module.made(), Some(setup()));
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("own", true);
    // What the user did would keep it.
    acts(&app, "own", Cause::Page);
    let (ask, _) = asked(&app);

    app.send(ToHost::Hide(ViewId(1)));
    // The question holds it: were it over by now, the question would be taken back.
    app.answer(ask, encode(&true));

    app.until(|notice| match notice {
        FromHost::CancelAsk(_) => panic!("it rests with a question open"),
        FromHost::Addons(own) => (own[0].condition == Condition::Resting).then_some(()),
        _ => None,
    });
    app.show(2, "own", "page", About::None);
    app.shown(2);
}

/// Regression: every start, rest and changed setting sent the packages of all add-ons, some 180 KB,
/// to every client, the recorder among them, which has no use for one.
///
/// A window hears how the one add-on stands. The user's word is answered also where it changes
/// nothing, since the window waits for it; and a client that does not know the word gets the list.
#[test]
fn a_switch_tells_a_window_of_one_add_on_an_older_one_of_all_and_the_recorder_nothing() {
    let place = Place::new("stand");
    for id in ["one", "other"] {
        place.package(id, &answers(&setup(), 1), Some(setup()));
    }
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    let recorder = App::connect(&place.pipe, Who::Recorder).unwrap();
    let older = place.older_tool();
    let welcomed = |app: &App| match app.notices.recv().unwrap() {
        FromHost::Welcome { addons, .. } => addons.len(),
        other => panic!("{other:?} came first"),
    };
    assert_eq!([&app, &older, &recorder].map(welcomed), [2, 2, 0]);

    // The second word changes nothing, and both may be done in one turn.
    app.send(ToHost::Switch { addon: "one".to_owned(), is_on: true });
    app.send(ToHost::Switch { addon: "one".to_owned(), is_on: false });
    let last = |app: &App| {
        let is_off = |own: &AddonState| own.package.id == "one" && !own.is_on;
        loop {
            match app.notices.recv().unwrap() {
                FromHost::Stand(own) if own.iter().any(is_off) => return (true, own),
                FromHost::Addons(own) if own.iter().any(is_off) => return (false, own),
                _ => {}
            }
        }
    };
    let (is_short, own) = last(&app);
    assert!(is_short && own.len() == 1, "the other one is as it was: {own:?}");
    let alone = Package { id: "one".to_owned(), ..Package::default() };
    assert_eq!(own[0].package, alone, "its package is the window's already");
    let (is_short, all) = last(&older);
    assert!(!is_short && all.len() == 2);
    app.send(ToHost::Switch { addon: "one".to_owned(), is_on: false });
    assert!(last(&app).0, "it was off already, and the window waits for the word");

    // The recorder's next word is the answer to its own.
    let (game, data) = ("nobody's".to_owned(), Blob::default());
    recorder.send(ToHost::Heard { ask: 5, game, data });
    let next = recorder.notices.recv().unwrap();
    assert!(matches!(next, FromHost::Step { answer: Some(_), .. }), "{next:?}");
}

/// A game begins and ends, a window comes and goes: the program behaves by it at once, and the end
/// of the recorder is the end of its games.
#[test]
fn the_program_goes_behind_a_game_and_comes_forward_for_a_window() {
    let place = Place::new("stance");
    let (says, said) = channel();
    let behave = Box::new(move |stance| says.send(stance).unwrap());
    let _host = place.host(Limits::default(), Seams { behave, ..Seams::default() });
    let app = place.app(Who::App);
    assert_eq!(said.recv().unwrap(), Stance::Seen);
    let recorder = place.app(Who::Recorder);
    recorder.send(ToHost::Running(vec![run(1, 0)]));
    assert_eq!(said.recv().unwrap(), Stance::BesideGame);
    // It was closed: only its last clips are written.
    recorder.send(ToHost::Running(vec![run(1, 99)]));
    assert_eq!(said.recv().unwrap(), Stance::Seen);
    recorder.send(ToHost::Running(vec![run(2, 0)]));
    assert_eq!(said.recv().unwrap(), Stance::BesideGame);
    drop(recorder);
    assert_eq!(said.recv().unwrap(), Stance::Seen);
    drop(app);
    assert_eq!(said.recv().unwrap(), Stance::Unseen);
}

#[test]
fn a_view_of_a_long_list_gets_the_clip_that_changed_alone() {
    let place = Place::new("update");
    let says = |text: &str| {
        let kind = Kind::text(text, TextStyle::default());
        let content = Blob(encode(&Content::View(Node { kind, ..Node::default() })));
        vec![FromAddon::Shown { view: ViewId(ASKED), revision: 1, content }]
    };
    let module = Module::new(setup()).on("Ahead", "", Vec::new()).on("Show", "", says("whole")).on(
        "Update",
        "",
        says("changed"),
    );
    place.package("own", &module.made(), Some(setup()));
    let sidecar = include_str!("clip.json");
    let own = |id: u128| sidecar.replace("0a1b2c3d4e5f4a6b8c7d9e0f1a2b3c4d", &format!("{id:032x}"));
    for id in 1..=5 {
        place.clip(id, &own(id), 1);
    }
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("own", true);
    let words = || {
        let Content::View(node) = app.shown(1).1 else { return Vec::new() };
        node.words().into_iter().map(str::to_owned).collect::<Vec<_>>()
    };
    app.show(1, "own", "page", About::Library("cs2".to_owned()));
    assert_eq!(words(), ["whole"]);

    // One that is as it was asks nobody anything; the other one changed.
    app.send(ToHost::ClipsChanged(vec![ClipId(2)]));
    place.clip(3, &own(3).replace("Ace on Mirage", "Clutch"), 1);
    app.send(ToHost::ClipsChanged(vec![ClipId(3)]));
    assert_eq!(words(), ["changed"]);
}

#[test]
fn a_view_of_the_wall_is_asked_again_when_that_shows_something_else() {
    let place = Place::new("wall");
    let module = Module::new(setup()).on("Show", "", vec![shown()]);
    place.package("own", &module.made(), Some(setup()));
    let _host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.switch("own", true);
    app.show(1, "own", "page", About::Wall);
    app.shown(1);
    app.send(ToHost::Wall(Box::new(ShownWall { all: 3, ..ShownWall::default() })));
    app.shown(1);
}

#[test]
fn who_asks_an_add_on_the_user_removes_hears_that_the_answer_is_lost_and_its_folder_goes() {
    let place = Place::new("removed");
    // It is asked and never answers.
    let module = Module::new(reader()).on("Show", "", vec![shown()]).made();
    let folder = place.paths.user_packages_dir().join("theirs");
    write_package(&folder, "theirs", &module, reader());
    let host = place.host(Limits::default(), Seams::default());
    let (app, recorder) = (place.app(Who::App), place.app(Who::Recorder));
    app.switch("theirs", true);
    recorder.send(ToHost::Heard { ask: 1, game: "game".to_owned(), data: Blob::default() });
    // Nothing else starts it, so the question is with it.
    app.state("theirs", |own| own.condition == Condition::Working);

    app.send(ToHost::Remove { addon: "theirs".to_owned() });

    let answer = recorder.until(|notice| match notice {
        FromHost::Step { answer, .. } => answer,
        _ => None,
    });
    assert_eq!(answer.result.unwrap_err().kind, FaultKind::Lost);
    drop(host);
    assert!(!folder.exists());
}

#[test]
fn every_window_hears_of_a_picture_an_add_on_kept_anew() {
    let place = Place::new("picture");
    let op = Op::KeepPicture { name: "cover".to_owned(), data: Blob(vec![1, 2, 3]) };
    let module = Module::new(setup()).on("Show", "", vec![shown(), does(1, op)]);
    place.package("own", &module.made(), Some(setup()));
    let _host = place.host(Limits::default(), Seams::default());
    let (app, other) = (place.app(Who::App), place.app(Who::App));
    other.state("own", |_| true);
    app.switch("own", true);

    app.show(1, "own", "page", About::None);

    let kept = other.until(|notice| match notice {
        FromHost::PictureKept { addon, name } => Some((addon, name)),
        _ => None,
    });
    assert_eq!(kept, ("own".to_owned(), "cover".to_owned()));
    let file = place.paths.kept_picture_file("own", "cover");
    assert_eq!(std::fs::read(file).unwrap(), [1, 2, 3]);
}

#[test]
fn the_cause_of_a_failure_reaches_whoever_listens() {
    let place = Place::new("cause");
    let [what, text, detail] = ["save", "It was not saved", "the disk is full"].map(str::to_owned);
    let failed = FromAddon::Failed { what, text, detail };
    let module = Module::new(setup()).on("Show", "", vec![shown(), failed]);
    place.package("own", &module.made(), Some(setup()));
    let _host = place.host(Limits::default(), Seams::default());
    let (app, tool) = (place.app(Who::App), place.app(Who::Tool));
    tool.state("own", |_| true);
    app.switch("own", true);

    app.show(1, "own", "page", About::None);

    let cause = tool.until(|notice| match notice {
        FromHost::Failed { detail, .. } => Some(detail),
        _ => None,
    });
    assert_eq!(cause, "the disk is full");
}

/// Says which clip a copy is made of when it begins, and goes on until it is told to end or
/// nobody wants it.
struct Copies {
    began: Sender<ClipId>,
    ends: Arc<Mutex<Receiver<()>>>,
}

/// What [`Copies`] says when a file is given back.
const GIVEN_BACK: ClipId = ClipId(0);

impl MediaWork for Copies {
    fn run(&self, op: MediaOp, work: &Work) -> Result<Blob, Fault> {
        let clip = if let MediaOp::Portable { clip, .. } = op { clip } else { GIVEN_BACK };
        assert!(self.began.send(clip).is_ok());
        if clip == ClipId(1) {
            work.await_cancel();
        } else if clip != GIVEN_BACK {
            assert!(self.ends.lock().is_ok_and(|ends| ends.recv().is_ok()));
        }
        Ok(Blob::default())
    }

    fn temp_file(&self, _: &str, _: &str) -> Option<(PathBuf, Vec<ClipId>)> {
        None
    }

    fn forget(&self, _: &str) {}
}

/// Gives a file back: the one called `slow` never, but it says when it began.
struct Files(Sender<()>);

impl MediaWork for Files {
    fn run(&self, op: MediaOp, work: &Work) -> Result<Blob, Fault> {
        if matches!(op, MediaOp::GiveBack { name } if name == "slow") {
            // The test waits for the first alone.
            let _heard = self.0.send(());
            work.await_cancel();
        }
        Ok(Blob::default())
    }

    fn temp_file(&self, _: &str, _: &str) -> Option<(PathBuf, Vec<ClipId>)> {
        None
    }

    fn forget(&self, _: &str) {}
}

#[test]
fn a_hundred_slow_things_of_one_add_on_hold_up_nothing_of_another() {
    let place = Place::new("share");
    let gives =
        |ticket, name: &str| does(ticket, Op::Media(MediaOp::GiveBack { name: name.to_owned() }));
    let slow = (1..=100).map(|ticket| gives(ticket, "slow")).chain([shown()]).collect();
    let slow = Module::new(setup()).on("Show", "", slow);
    place.package("slow", &slow.made(), Some(setup()));
    let line = FromAddon::Log { level: Level::Info, text: "done".to_owned() };
    let quick =
        Module::new(setup()).on("Show", "", vec![gives(1, "quick")]).on("Done", "", vec![line]);
    place.package("quick", &quick.made(), Some(setup()));
    let (began, begins) = channel();
    let seams = Seams { media: Box::new(Files(began)), ..Seams::default() };
    let _host = place.host(Limits::default(), seams);
    let app = place.app(Who::Tool);
    app.switch("slow", true);
    app.switch("quick", true);
    app.show(1, "slow", "page", About::None);
    // All hundred were asked for at once.
    begins.recv().unwrap();

    app.show(2, "quick", "page", About::None);

    app.until(|notice| matches!(notice, FromHost::Log { .. }).then_some(()));
}

#[test]
fn a_video_nobody_clicked_for_waits_for_the_end_of_the_game() {
    let place = Place::new("held");
    let copy = |ticket, clip| {
        let op = MediaOp::Portable { clip: ClipId(clip), max_height: 720, max_bytes: Some(1) };
        does(ticket, Op::Media(op))
    };
    let give_back = does(3, Op::Media(MediaOp::GiveBack { name: "copy".to_owned() }));
    let setup = Setup { listens: vec![topic::GAME_STARTED.to_owned()], ..reader() };
    let module = Module::new(setup.clone())
        .on("Show", "", vec![copy(1, 1), shown()])
        .on("Act", "", vec![copy(2, 2)])
        .on("Event", "", vec![give_back]);
    place.package("own", &module.made(), Some(setup));
    let ((began, begins), (ends, is_over)) = (channel(), channel());
    let media = Copies { began, ends: Arc::new(Mutex::new(is_over)) };
    let _host = place.host(Limits::default(), Seams { media: Box::new(media), ..Seams::default() });
    let (app, recorder) = (place.app(Who::App), place.app(Who::Recorder));
    app.switch("own", true);
    app.show(1, "own", "page", About::None);
    let (revision, _) = app.shown(1);
    assert_eq!(begins.recv().unwrap(), ClipId(1));

    recorder.send(ToHost::Running(vec![run(1, 0)]));
    assert_eq!(begins.recv().unwrap(), GIVEN_BACK, "this costs the game nothing");
    app.send(ToHost::Act {
        view: ViewId(1),
        revision,
        action: 0,
        value: Value::None,
        cause: Cause::User,
    });
    assert_eq!(begins.recv().unwrap(), ClipId(2), "a click does not wait");
    ends.send(()).unwrap();
    recorder.send(ToHost::Running(Vec::new()));

    assert_eq!(begins.recv().unwrap(), ClipId(1), "it begins again after the game");
}

#[test]
fn a_loop_that_one_click_began_waits_for_the_end_of_the_game() {
    let place = Place::new("loop");
    let copy = |ticket, clip| {
        let op = MediaOp::Portable { clip: ClipId(clip), max_height: 720, max_bytes: Some(1) };
        does(ticket, Op::Media(op))
    };
    let says = |text: &str| FromAddon::Log { level: Level::Info, text: text.to_owned() };
    let setup = Setup { listens: vec![topic::GAME_STARTED.to_owned()], ..reader() };
    let module = Module::new(setup.clone())
        .on("Event", "", vec![says("a game runs")])
        .on("Show", "", vec![shown()])
        .on("Act", "", vec![does(1, Op::Sleep(Span(0)))])
        .on("Done", "", vec![copy(2, 1), says("woke")])
        .on("Run", "", vec![copy(3, 2)]);
    place.package("own", &module.made(), Some(setup));
    let ((began, begins), (ends, is_over)) = (channel(), channel());
    let media = Copies { began, ends: Arc::new(Mutex::new(is_over)) };
    let _host = place.host(Limits::default(), Seams { media: Box::new(media), ..Seams::default() });
    let (app, recorder) = (place.app(Who::Tool), place.app(Who::Recorder));
    app.switch("own", true);
    let hears_a_line = || app.until(|notice| matches!(notice, FromHost::Log { .. }).then_some(()));
    recorder.send(ToHost::Running(vec![run(1, 0)]));
    // The recorder has a pipe of its own: the click could pass the game on the way.
    hears_a_line();

    click(&app, "own");
    hears_a_line();
    let (addon, contribution) = ("own".to_owned(), "page".to_owned());
    app.send(ToHost::Run(Whose { addon, contribution, ..Whose::default() }));

    // One video at a time: had the first begun, this one would come after it.
    assert_eq!(begins.recv().unwrap(), ClipId(2), "it waits, and a click does not");
    ends.send(()).unwrap();
}

#[test]
fn a_game_is_over_once_and_after_its_last_clip_is_in_the_library() {
    let place = Place::new("over");
    let setup = Setup { listens: vec![topic::GAME_ENDED.to_owned()], ..reader() };
    // At each end it says a line and marks the clip, which it can only when the library has it.
    let clips = vec![ClipId(CLIP)];
    let line = FromAddon::Log { level: Level::Info, text: "over".to_owned() };
    let mark = does(1, Op::Clips(ClipOp::SetFavourite { clips, is_on: true }));
    let module = Module::new(setup.clone()).on("Event", "", vec![line, mark]);
    place.package("game", &module.made(), Some(setup));
    let _host = place.host(Limits::default(), Seams::default());
    let (tool, recorder) = (place.app(Who::Tool), place.app(Who::Recorder));
    tool.switch("game", true);

    // Away and back again is no end, and neither is a window that is closed.
    let other = GameRun { id: RunId(2), game: "other".into(), ..GameRun::default() };
    recorder.send(ToHost::Running(vec![run(1, 0)]));
    recorder.send(ToHost::Running(vec![other.clone(), run(1, 0)]));
    recorder.send(ToHost::Running(vec![run(1, 0), other.clone()]));
    recorder.send(ToHost::Running(vec![run(1, 99), other.clone()]));
    place.clip(CLIP, include_str!("clip.json"), 1);
    let video = place.paths.clips_dir().join("cs2").join(format!("clip {CLIP}.mp4"));
    recorder.send(ToHost::Saved { clip: ClipId(CLIP), video: video.display().to_string() });
    recorder.send(ToHost::Running(vec![other]));

    let mut ends = 0;
    tool.until(|notice| {
        ends += usize::from(matches!(notice, FromHost::Log { .. }));
        matches!(notice, FromHost::ClipsChanged(_)).then_some(())
    });
    assert_eq!(ends, 1);
}

#[test]
fn a_window_that_does_not_read_holds_up_no_game() {
    let place = Place::new("slow");
    let content = Blob(encode(&Content::Nothing));
    let content = Blob([content.0, vec![0; 2 << 20]].concat());
    let large = || {
        let content = content.clone();
        vec![FromAddon::Shown { view: ViewId(ASKED), revision: 1, content }]
    };
    let read = vec![FromAddon::Returned { call: ASKED, result: Ok(Blob(vec![1])) }];
    let module =
        Module::new(reader()).on("Show", "", large()).on("Act", "", large()).on("Call", "", read);
    place.package("game", &module.made(), Some(reader()));
    let _host = place.host(Limits::default(), Seams::default());
    let (window, reads_on) = place.stalling_app();
    let (app, recorder) = (place.app(Who::Tool), place.app(Who::Recorder));
    app.switch("game", true);

    // Far more than waits for a window in its pipe.
    for view in 0..50 {
        window.send(ToHost::Show {
            view: ViewId(view),
            addon: "game".to_owned(),
            contribution: "page".to_owned(),
            about: About::None,
        });
    }
    app.show(1, "game", "page", About::None);
    app.shown_raw(1);
    let (game, data) = ("game".to_owned(), Blob::default());
    recorder.send(ToHost::Heard { ask: 1, game, data });
    recorder.until(|notice| matches!(notice, FromHost::Step { answer: Some(_), .. }).then_some(()));

    drop(reads_on);
    for view in 0..50 {
        window.shown_raw(view);
    }
}

#[test]
fn a_host_of_an_older_contract_ends_when_a_newer_program_comes() {
    let place = Place::new("contract");
    let host = place.host(Limits::default(), Seams::default());
    let app = place.app(Who::App);
    app.send(ToHost::Hello { who: Who::App, contract: CONTRACT + 1, speaks: SPEAKS });
    host.wait();
}
