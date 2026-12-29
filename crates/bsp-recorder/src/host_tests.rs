//! The line to the add-on host against a host's pipe in this process. Every step waits for a
//! message, none for a time.

use std::sync::atomic::AtomicUsize;

use backspin_contract::op::{Fault, FaultKind, RecorderOp};
use bsp_integration::{LogQuery, Reach, Reached, Said};
use bsp_ipc::{ClientId, HostServer};
use bsp_model::game::GameId;
use bsp_model::time::{ManualClock, WallTime};

use super::*;

/// The number of the first message the engine takes.
const FIRST: u64 = 41;
static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A host that is started by the line, and what it heard.
struct Stage {
    name: String,
    starts: Receiver<()>,
    link: HostLink,
    /// What the engine gets.
    engine: Receiver<FromHost>,
}

type Commands = Receiver<(ClientId, ToHost)>;

impl Stage {
    /// The line; `serve` is what starting the host does.
    fn new(serve: impl Fn(&str) + Send + 'static) -> Self {
        Self::at(Arc::new(ManualClock::default()), serve)
    }

    /// [`Self::new`] on `clock`.
    fn at(clock: Arc<dyn Clock>, serve: impl Fn(&str) + Send + 'static) -> Self {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!(r"\\.\pipe\bsp-recorder-host-test.{}.{number}", std::process::id());
        let (started, starts) = mpsc::channel();
        let own = name.clone();
        let start = Box::new(move || {
            let _over = started.send(());
            serve(&own);
            Ok(())
        });
        let link = HostLink::new(name.clone(), start, clock).unwrap();
        let (heard, engine) = mpsc::channel();
        let numbers = AtomicU64::new(FIRST);
        link.listen(move |said| {
            let _over = heard.send(said);
            numbers.fetch_add(1, Ordering::Relaxed)
        });
        Self { name, starts, link, engine }
    }
}

fn server(name: &str) -> (HostServer, Commands) {
    let (heard, commands) = mpsc::channel();
    let serve = move |client, command| {
        let _over = heard.send((client, command));
    };
    (HostServer::start(name, serve).unwrap(), commands)
}

fn next(heard: &Commands) -> (ClientId, ToHost) {
    heard.recv().unwrap()
}

fn kovaaks() -> &'static Game {
    bsp_games::by_id(&GameId::new("kovaaks")).unwrap()
}

fn runs() -> ToHost {
    ToHost::Running(vec![GameRun { game: "kovaaks".to_owned(), ..GameRun::default() }])
}

/// The first word starts the host; it hears who is there and which game runs, answers a question,
/// and what the add-on said in that step reached the engine before the answer.
#[test]
fn what_an_add_on_said_in_a_step_is_there_before_its_answer() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    stage.link.needs(Needs::Games);
    stage.link.tell(runs());
    stage.starts.recv().unwrap();
    let (host, heard) = up.recv().unwrap();
    let (client, hello) = next(&heard);
    assert!(matches!(hello, ToHost::Hello { who: Who::Recorder, contract: CONTRACT }));
    assert_eq!(next(&heard).1, runs(), "said once, although it was the first word too");

    let code = stage.link.code(kovaaks());
    let round = GameAsk::Round { got: Vec::new(), at: Timestamp::default() };
    let asked = thread::spawn(move || code.ask(round));
    let (_, question) = next(&heard);
    let ToHost::Heard { ask, game, data } = question else { panic!("{question:?}") };
    assert_eq!(game, "kovaaks");
    assert!(matches!(decode::<GameAsk>(&data.0).unwrap(), GameAsk::Round { .. }));
    let ops = vec![RecorderOp::Now { name: "run".to_owned(), value: Blob(vec![1]) }];
    let result = Ok(Blob(encode(&GameAnswer::Said(Said::default()))));
    let step = |answer| FromHost::Step { addon: "kovaaks".to_owned(), ops: ops.clone(), answer };
    host.send(client, &step(Some(Answered { ask, result }))).unwrap();

    let said = Said { step: Some(FIRST), ..Said::default() };
    assert!(asked.join().unwrap() == GameAnswer::Said(said), "the answer names its step");
    assert_eq!(stage.engine.try_recv().unwrap(), step(None), "which was there before the answer");
}

/// A host that dies answers nobody: whoever waits hears so, the engine hears that every add-on is
/// silent, and since it did not live long it is not started again at once.
#[test]
fn a_host_that_dies_leaves_nobody_waiting() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    stage.link.needs(Needs::Games);
    stage.link.tell(runs());
    let (host, heard) = up.recv().unwrap();
    let code = stage.link.code(kovaaks());
    let asked = thread::spawn(move || code.ask(GameAsk::Silent));
    while !matches!(next(&heard).1, ToHost::Heard { .. }) {}

    drop(host);
    assert!(matches!(asked.join().unwrap(), GameAnswer::Gone(_)));
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));
    let code = stage.link.code(kovaaks());
    assert!(matches!(code.ask(GameAsk::Silent), GameAnswer::Gone(_)));
    assert_eq!(stage.starts.try_iter().count(), 1, "{}", stage.name);
}

/// An add-on that did not answer is a fault, which reaches the source as such.
#[test]
fn a_fault_of_the_add_on_is_no_answer() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    stage.link.needs(Needs::Games);
    let code = stage.link.code(kovaaks());
    let asked = thread::spawn(move || code.ask(GameAsk::Silent));
    let (host, heard) = up.recv().unwrap();
    let (client, ask) = loop {
        if let (client, ToHost::Heard { ask, .. }) = next(&heard) {
            break (client, ask);
        }
    };
    let fault = Fault { kind: FaultKind::Failed, text: "it stopped".to_owned() };
    let answer = Some(Answered { ask, result: Err(fault) });
    let step = FromHost::Step { addon: String::new(), ops: Vec::new(), answer };
    host.send(client, &step).unwrap();
    let answer = asked.join().unwrap();
    assert!(matches!(answer, GameAnswer::Gone(why) if why == "it stopped"));
}

/// An add-on that works in the background has its host without a game and without a word.
#[test]
fn an_add_on_that_works_in_the_background_has_a_host_before_any_game_runs() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    stage.link.needs(Needs::Always);
    let (_host, heard) = up.recv().unwrap();
    assert!(matches!(next(&heard).1, ToHost::Hello { who: Who::Recorder, .. }));
    assert_eq!(next(&heard).1, ToHost::Running(Vec::new()));
}

/// A host that dies young is not started again at once; the next clip brings it back for an add-on
/// that works in the background, and is told to it.
#[test]
fn the_next_clip_brings_back_a_host_that_died_young() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let (serves, up) = mpsc::channel();
    let own = Arc::clone(&clock) as Arc<dyn Clock>;
    let stage = Stage::at(own, move |name| serves.send(server(name)).unwrap());
    stage.link.needs(Needs::Always);
    let (host, heard) = up.recv().unwrap();
    assert!(matches!(next(&heard).1, ToHost::Hello { .. }));
    drop(host);
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));
    // Answered once the line is given up.
    let code = stage.link.code(kovaaks());
    assert!(matches!(code.ask(GameAsk::Silent), GameAnswer::Gone(_)));
    assert_eq!(stage.starts.try_iter().count(), 1);

    clock.advance(LIVES);
    let saved = ToHost::Saved("clip.mp4".to_owned());
    stage.link.tell(saved.clone());
    let (_host, heard) = up.recv().unwrap();
    assert!(matches!(next(&heard).1, ToHost::Hello { .. }));
    assert_eq!(next(&heard).1, ToHost::Running(Vec::new()));
    assert_eq!(next(&heard).1, saved);
}

/// While a host that died young is not started again, a clip is saved and the game ends. The end of
/// the pause brings one, although nothing more is said, and an add-on hears of both once, in their
/// order, with the game they belong to before them.
#[test]
fn what_an_add_on_must_not_miss_waits_for_the_next_host() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let (serves, up) = mpsc::channel();
    let own = Arc::clone(&clock) as Arc<dyn Clock>;
    let stage = Stage::at(own, move |name| serves.send(server(name)).unwrap());
    stage.link.needs(Needs::Games);
    stage.link.tell(runs());
    let (host, heard) = up.recv().unwrap();
    assert!(matches!(next(&heard).1, ToHost::Hello { .. }));
    drop(host);
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));

    let saved = ToHost::Saved("clip.mp4".to_owned());
    stage.link.tell(saved.clone());
    stage.link.tell(ToHost::Running(Vec::new()));
    // Its answer says that the line took what was told before it.
    let code = stage.link.code(kovaaks());
    let is_there = || !matches!(code.ask(GameAsk::Silent), GameAnswer::Gone(_));
    let look = || stage.link.0.does(Do::Look);
    clock.advance(LIVES - TimeSpan::from_millis(1));
    look();
    assert!(!is_there());
    assert_eq!(stage.starts.try_iter().count(), 1, "not before the pause is over");

    clock.advance(TimeSpan::from_millis(1));
    look();
    let (_host, heard) = up.recv().unwrap();
    assert!(matches!(next(&heard).1, ToHost::Hello { .. }));
    assert_eq!(next(&heard).1, runs());
    assert_eq!(next(&heard).1, saved);
    assert_eq!(next(&heard).1, ToHost::Running(Vec::new()));
    look();
    let another = ToHost::Saved("another.mp4".to_owned());
    stage.link.tell(another.clone());
    assert_eq!(next(&heard).1, another, "each once");
}

/// Regression: with more kept than fits, the word that named the game went first, and an add-on
/// heard of clips that belonged to none.
#[test]
fn the_clips_of_a_long_evening_without_a_host_still_belong_to_their_game() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)));
    let (serves, up) = mpsc::channel();
    let own = Arc::clone(&clock) as Arc<dyn Clock>;
    let stage = Stage::at(own, move |name| serves.send(server(name)).unwrap());
    stage.link.needs(Needs::Games);
    stage.link.tell(runs());
    let (host, heard) = up.recv().unwrap();
    assert!(matches!(next(&heard).1, ToHost::Hello { .. }), "it is there before it goes");
    drop(host);
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));

    let saved = |clip: usize| ToHost::Saved(format!("{clip}.mp4"));
    for clip in 0..MOST_KEPT {
        stage.link.tell(saved(clip));
    }
    // Its answer says that the line took what was told before it.
    let code = stage.link.code(kovaaks());
    assert!(matches!(code.ask(GameAsk::Silent), GameAnswer::Gone(_)));
    clock.advance(LIVES);
    stage.link.0.does(Do::Look);
    let (_host, heard) = up.recv().unwrap();
    assert!(matches!(next(&heard).1, ToHost::Hello { .. }));
    assert_eq!(next(&heard).1, runs());
    assert_eq!(next(&heard).1, saved(1), "the oldest clip made room");
}

/// Regression-prone (`AGENTS.md`, Secrets): a match report's session goes over the line, and no
/// text made of its messages, or of an answer that does not read, holds it.
#[test]
fn no_text_of_the_line_holds_a_credential() {
    const MARKER: &str = "s3cr3t-Marker-7781";
    let holds = |text: &str| {
        let numbers = format!("{:?}", MARKER.as_bytes());
        text.contains(MARKER) || text.contains(numbers.trim_matches(['[', ']']))
    };
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    stage.link.needs(Needs::Games);
    let code = stage.link.code(kovaaks());
    let of = LogQuery::new(&MARKER);
    let got = vec![Reached::Loopback(Ok(MARKER.to_owned()))];
    let asked = thread::spawn(move || code.ask(GameAsk::Report { of, got }));
    let (host, heard) = up.recv().unwrap();
    let (client, question) = loop {
        if let (client, question @ ToHost::Heard { .. }) = next(&heard) {
            break (client, question);
        }
    };
    assert!(!holds(&format!("{question:?}")), "the question's text");
    let ToHost::Heard { ask, data, .. } = question else { unreachable!() };
    assert!(data.0.windows(MARKER.len()).any(|part| part == MARKER.as_bytes()), "it is in there");

    let header = ("Authorization".to_owned(), MARKER.to_owned());
    let reach = Reach::Loopback { port: 1, path: MARKER.to_owned(), header };
    let whole = Answered { ask, result: Ok(Blob(encode(&GameAnswer::Reach(reach)))) };
    assert!(!holds(&format!("{whole:?}")), "the answer's text");
    // A reader names a variant it does not know, so such an answer is the worst one.
    let answer = Some(Answered { ask, result: Ok(Blob(encode(&MARKER))) });
    host.send(client, &FromHost::Step { addon: String::new(), ops: Vec::new(), answer }).unwrap();
    let GameAnswer::Gone(why) = asked.join().unwrap() else { panic!("it read") };
    assert!(!holds(&why), "the reason");
}

/// While no add-on with code is on, nothing starts a host.
#[test]
fn without_an_add_on_there_is_no_host() {
    let stage = Stage::new(|_| {});
    stage.link.tell(runs());
    let code = stage.link.code(kovaaks());
    assert!(matches!(code.ask(GameAsk::Silent), GameAnswer::Gone(_)));
    assert_eq!(stage.starts.try_iter().count(), 0);
}
