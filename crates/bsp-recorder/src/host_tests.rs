//! The line to the add-on host against a host's pipe in this process. Every step waits for a
//! message, none for a time.

use std::sync::atomic::AtomicUsize;

use backspin_contract::link::About;
use backspin_contract::op::{Fault, FaultKind, RecorderOp};
use bsp_integration::{LogQuery, PollMemory, Reach, Reached, Said};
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

    /// The line looks at its deadline; everything told before is done then.
    fn look(&self) {
        let (done, is_done) = mpsc::channel();
        self.link.0.does(Do::Look(done));
        is_done.recv().unwrap();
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

/// A question every game with a local API answers.
fn question() -> GameAsk {
    GameAsk::Silent(PollMemory::default())
}

/// The next question the host hears, with its number.
fn asked(heard: &Commands) -> (ClientId, u64) {
    loop {
        if let (client, ToHost::Heard { ask, .. }) = next(heard) {
            return (client, ask);
        }
    }
}

fn answer(host: &HostServer, (client, ask): (ClientId, u64), result: Result<GameAnswer, Fault>) {
    let result = result.map(|answer| Blob(encode(&answer)));
    let answer = Some(Answered { ask, result });
    let step = FromHost::Step { addon: String::new(), ops: Vec::new(), answer };
    host.send(client, &step).unwrap();
}

fn manual() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)))
}

fn runs() -> ToHost {
    ToHost::Running(vec![GameRun { game: "kovaaks".to_owned(), ..GameRun::default() }])
}

/// The entry of an add-on in the tray menu.
fn picked() -> ToHost {
    let (addon, contribution) = ("lamp".to_owned(), "on".to_owned());
    ToHost::Run { addon, contribution, about: About::None }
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
    let round =
        GameAsk::Round { got: Vec::new(), at: Timestamp::default(), memory: PollMemory::default() };
    let asked = thread::spawn(move || code.ask(round));
    let (_, question) = next(&heard);
    let ToHost::Heard { ask, game, data } = question else { panic!("{question:?}") };
    assert_eq!(game, "kovaaks");
    assert!(matches!(decode::<GameAsk>(&data.0).unwrap(), GameAsk::Round { .. }));
    let ops = vec![RecorderOp::Now { name: "run".to_owned(), value: Blob(vec![1]) }];
    let answer = GameAnswer::Said(Said::default(), PollMemory::default());
    let result = Ok(Blob(encode(&answer)));
    let step = |answer| FromHost::Step { addon: "kovaaks".to_owned(), ops: ops.clone(), answer };
    host.send(client, &step(Some(Answered { ask, result }))).unwrap();

    let said = Said { step: Some(FIRST), ..Said::default() };
    let answer = GameAnswer::Said(said, PollMemory::default());
    assert!(asked.join().unwrap() == answer, "the answer names its step");
    assert_eq!(stage.engine.try_recv().unwrap(), step(None), "which was there before the answer");
}

/// A host that dies with a question open: the engine hears that every add-on is silent, and since
/// the host did not live long it is not started again at once. The next one gets the same question
/// and its answer reaches whoever asked, who noticed nothing.
#[test]
fn a_question_outlives_the_host_that_died_on_it() {
    let clock = manual();
    let (serves, up) = mpsc::channel();
    let own = Arc::clone(&clock) as Arc<dyn Clock>;
    let stage = Stage::at(own, move |name| serves.send(server(name)).unwrap());
    stage.link.needs(Needs::Games);
    stage.link.tell(runs());
    let (host, heard) = up.recv().unwrap();
    let code = stage.link.code(kovaaks());
    let waits = thread::spawn(move || code.ask(question()));
    let (_, first) = asked(&heard);

    drop(host);
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));
    stage.look();
    assert_eq!(stage.starts.try_iter().count(), 1, "{}", stage.name);
    clock.advance(LIVES);
    stage.look();
    let (host, heard) = up.recv().unwrap();
    assert!(matches!(next(&heard).1, ToHost::Hello { .. }));
    assert_eq!(next(&heard).1, runs());
    let (client, again) = asked(&heard);
    assert_eq!(again, first, "the same question");
    answer(&host, (client, again), Ok(GameAnswer::Silent(PollMemory::default())));
    assert!(matches!(waits.join().unwrap(), GameAnswer::Silent(_)));
}

/// An add-on that ends on a question gets it once more and once more; then it has no answer. Any
/// other fault is none at once, and whoever stops asking waits for nothing.
#[test]
fn a_question_that_ends_its_add_on_is_given_up_after_a_few_tries() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    stage.link.needs(Needs::Games);
    let ask = || {
        let code = stage.link.code(kovaaks());
        let own = Arc::clone(&code);
        (code, thread::spawn(move || own.ask(question())))
    };
    let fault = |kind, text: &str| Err(Fault { kind, text: text.to_owned() });
    let (_, waits) = ask();
    let (host, heard) = up.recv().unwrap();
    for _ in 0..MOST_TRIES {
        answer(&host, asked(&heard), fault(FaultKind::Lost, "it trapped"));
    }
    assert!(matches!(waits.join().unwrap(), GameAnswer::Gone(why) if why == "it trapped"));

    let (_, waits) = ask();
    answer(&host, asked(&heard), fault(FaultKind::Failed, "it stopped"));
    assert!(matches!(waits.join().unwrap(), GameAnswer::Gone(why) if why == "it stopped"));

    let (code, waits) = ask();
    asked(&heard);
    code.stop();
    assert!(matches!(waits.join().unwrap(), GameAnswer::Gone(_)));
    assert!(matches!(code.ask(question()), GameAnswer::Gone(_)), "from now on");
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

/// A host that dies young is not started again at once; the end of the pause brings it back for an
/// add-on that works in the background, although nothing is said, and not once that is switched off.
#[test]
fn an_add_on_that_works_in_the_background_gets_its_host_back_after_the_pause() {
    let clock = manual();
    let (serves, up) = mpsc::channel();
    let own = Arc::clone(&clock) as Arc<dyn Clock>;
    let stage = Stage::at(own, move |name| serves.send(server(name)).unwrap());
    stage.link.needs(Needs::Always);
    let (host, heard) = up.recv().unwrap();
    assert!(matches!(next(&heard).1, ToHost::Hello { .. }));
    drop(host);
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));
    stage.look();
    assert_eq!(stage.starts.try_iter().count(), 1);

    clock.advance(LIVES - TimeSpan::from_millis(1));
    stage.look();
    assert_eq!(stage.starts.try_iter().count(), 0, "not before the pause is over");
    clock.advance(TimeSpan::from_millis(1));
    stage.look();
    assert_eq!(stage.starts.try_iter().count(), 1);
    let (host, heard) = up.recv().unwrap();
    assert!(matches!(next(&heard).1, ToHost::Hello { .. }));
    assert_eq!(next(&heard).1, ToHost::Running(Vec::new()));

    drop(host);
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));
    stage.link.needs(Needs::Games);
    clock.advance(LIVES);
    stage.look();
    assert_eq!(stage.starts.try_iter().count(), 0, "nobody wants it any more");
}

/// A host that is about to end takes a line once more. It is no host that died young: the next one is
/// started at once, and the question that was under way is answered by it.
#[test]
fn a_host_on_its_way_out_holds_up_no_question() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    let (leaving, heard) = server(&stage.name);
    stage.link.needs(Needs::Games);
    let code = stage.link.code(kovaaks());
    let waits = thread::spawn(move || code.ask(question()));
    let (_, first) = asked(&heard);
    drop(leaving);

    let (host, heard) = up.recv().unwrap();
    assert!(matches!(next(&heard).1, ToHost::Hello { .. }));
    assert_eq!(next(&heard).1, ToHost::Running(Vec::new()));
    let (client, again) = asked(&heard);
    assert_eq!(again, first, "the same question");
    answer(&host, (client, again), Ok(GameAnswer::Silent(PollMemory::default())));
    assert!(matches!(waits.join().unwrap(), GameAnswer::Silent(_)));
}

/// While a host that died young is not started again, a clip is saved, the user picks an add-on's
/// entry in the tray menu and the game ends. The end of the pause brings one, although nothing more is
/// said, and an add-on hears of each once, in their order, with the game they belong to before them.
#[test]
fn what_an_add_on_must_not_miss_waits_for_the_next_host() {
    let clock = manual();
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
    stage.link.tell(picked());
    stage.link.tell(ToHost::Running(Vec::new()));
    clock.advance(LIVES - TimeSpan::from_millis(1));
    stage.look();
    assert_eq!(stage.starts.try_iter().count(), 1, "not before the pause is over");

    clock.advance(TimeSpan::from_millis(1));
    stage.look();
    let (_host, heard) = up.recv().unwrap();
    assert!(matches!(next(&heard).1, ToHost::Hello { .. }));
    assert_eq!(next(&heard).1, runs());
    assert_eq!(next(&heard).1, saved);
    assert_eq!(next(&heard).1, picked());
    assert_eq!(next(&heard).1, ToHost::Running(Vec::new()));
    stage.look();
    let another = ToHost::Saved("another.mp4".to_owned());
    stage.link.tell(another.clone());
    assert_eq!(next(&heard).1, another, "each once");
}

/// Regression: with more kept than fits, the word that named the game went first, and an add-on
/// heard of clips that belonged to none.
#[test]
fn the_clips_of_a_long_evening_without_a_host_still_belong_to_their_game() {
    let clock = manual();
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
    stage.look();
    clock.advance(LIVES);
    stage.look();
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
    assert!(matches!(code.ask(question()), GameAnswer::Gone(_)));
    assert_eq!(stage.starts.try_iter().count(), 0);
}

/// The recorder's part in the add-ons that work in the background: their host is started at a
/// reload of the settings while one is switched on, once, and never while none is.
#[test]
fn the_background_add_ons_are_asked_for_only_while_one_is_switched_on() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    let started = |stage: &Stage, needs: Needs| {
        stage.link.needs(needs);
        stage.look();
        stage.starts.try_iter().count()
    };
    assert_eq!(started(&stage, Needs::Nothing), 0, "off at the start and after a reload");
    assert_eq!(started(&stage, Needs::Always), 1, "switched on");
    let _host = up.recv().unwrap();
    assert_eq!(started(&stage, Needs::Always), 0, "still on: the one that runs");
    assert_eq!(started(&stage, Needs::Nothing), 0, "switched off: the host ends itself");
}

/// The user picks an add-on's entry in the tray menu while no game runs: that starts the host, which
/// is asked to run it, and what the add-on says comes to the tray under its name.
#[test]
fn an_entry_of_the_tray_menu_starts_the_host_and_its_word_comes_back() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    let (says, said) = mpsc::channel();
    stage.link.tells(move |balloon| says.send(balloon).unwrap());
    stage.link.needs(Needs::Games);
    stage.link.tell(picked());
    stage.starts.recv().unwrap();
    let (host, heard) = up.recv().unwrap();
    let client = loop {
        if let (client, message @ ToHost::Run { .. }) = next(&heard) {
            assert_eq!(message, picked());
            break client;
        }
    };
    let (from, text) = ("Lamp".to_owned(), "The lamp is on.".to_owned());
    host.send(client, &FromHost::Say { from, text, is_warning: false }).unwrap();
    let Balloon { title, text, is_warning } = said.recv().unwrap();
    assert_eq!((title.as_str(), text.as_str(), is_warning), ("Lamp", "The lamp is on.", false));
}
