//! The line to the add-on host against a host's pipe in this process. Every step waits for a
//! message, none for a time.

use std::sync::Weak;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::Receiver;
use std::thread;

use backspin_contract::link::{Who, Whose};
use backspin_contract::message::{GameRun, topic};
use backspin_contract::op::{Fault, FaultKind, RecorderOp};
use backspin_contract::package::{Package, Setup};
use bsp_integration::{LogQuery, PollMemory, Reach, Reached, Said, SaidEvent};
use bsp_ipc::{ClientId, HostServer};
use bsp_model::game::GameId;
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};

use super::keeper::{LIVES, MOST_KEPT, MOST_TRIES};
use super::*;
use crate::scratch::Scratch;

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
    folder: Scratch,
}

impl Stage {
    /// The line; `serve` is what starting the host does.
    fn new(serve: impl Fn(&str) + Send + 'static) -> Self {
        Self::at(Arc::new(ManualClock::default()), serve)
    }

    /// [`Self::new`] on `clock`.
    fn at(clock: Arc<dyn Clock>, serve: impl Fn(&str) + Send + 'static) -> Self {
        Self::after(Scratch::new("host-link"), clock, serve)
    }

    /// [`Self::at`] for a recorder that finds what the one before left in `folder`.
    fn after(
        folder: Scratch,
        clock: Arc<dyn Clock>,
        serve: impl Fn(&str) + Send + 'static,
    ) -> Self {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!(r"\\.\pipe\bsp-recorder-host-test.{}.{number}", std::process::id());
        let (started, starts) = mpsc::channel();
        let own = name.clone();
        let start = Box::new(move || {
            let _over = started.send(());
            serve(&own);
            Ok(())
        });
        let untold = folder.paths().untold_clips_file();
        let link = HostLink::new(name.clone(), start, clock, untold).unwrap();
        let (heard, engine) = mpsc::channel();
        let numbers = AtomicU64::new(FIRST);
        link.listen(move |said| {
            let _over = heard.send(said);
            numbers.fetch_add(1, Ordering::Relaxed)
        });
        Self { name, starts, link, engine, folder }
    }

    /// The recorder ends; what it left.
    fn ends(self) -> Scratch {
        self.link.close();
        self.folder
    }

    /// The line looks at its deadline; everything told before is done then. Whether it has a line
    /// it lets go of unless something comes.
    fn look(&self) -> bool {
        let (done, is_done) = mpsc::channel();
        self.link.0.does(Do::Look(done));
        is_done.recv().unwrap()
    }

    /// The host ended, and the line with it. A host on its way out may take the line once more by a
    /// place it has not closed yet ([`keeper`], A host reads what comes once it said Welcome): then
    /// the engine hears of that end too.
    fn is_left(&self) {
        let is_over = || {
            assert_eq!(self.engine.recv().unwrap(), FromHost::Silent(String::new()));
        };
        is_over();
        while self.look() {
            is_over();
        }
    }
}

/// What the one add-on needs that is on: it has code and brings `game`.
fn needs(game: &str, setup: Setup) -> Needs {
    let games = vec![format!(r#"{{"id":"{game}"}}"#)];
    let setup = Setup { games, ..setup };
    Needs::of([&Package { has_code: true, setup, ..Package::default() }])
}

/// One reads what the game says.
fn parser() -> Needs {
    needs("kovaaks", Setup::default())
}

/// One listens to `topics`.
fn listener(topics: &[&str]) -> Needs {
    let listens = topics.iter().map(|&own| own.to_owned()).collect();
    needs("kovaaks", Setup { listens, ..Setup::default() })
}

fn background() -> Needs {
    needs("kovaaks", Setup { works_in_background: true, ..Setup::default() })
}

/// What a host hears; it says Welcome when the test reads its Hello ([`next`]).
struct Commands {
    heard: Receiver<(ClientId, ToHost)>,
    host: Weak<HostServer>,
}

fn server(name: &str) -> (Arc<HostServer>, Commands) {
    let (says, heard) = mpsc::channel();
    let serve = move |client, command| {
        let _over = says.send((client, command));
    };
    let host = Arc::new(HostServer::start(name, serve).unwrap());
    let commands = Commands { heard, host: Arc::downgrade(&host) };
    (host, commands)
}

fn next(commands: &Commands) -> (ClientId, ToHost) {
    let (client, message) = commands.heard.recv().unwrap();
    if matches!(message, ToHost::Hello { .. }) {
        let host = commands.host.upgrade().unwrap();
        host.send(client, &FromHost::Welcome { contract: CONTRACT, addons: Vec::new() }).unwrap();
    }
    (client, message)
}

/// Says Welcome.
fn greet(commands: &Commands) {
    assert!(matches!(next(commands).1, ToHost::Hello { who: Who::Recorder, .. }));
}

/// It hears Hello, and nobody there says a word: a host on its way out.
fn ignore(commands: &Commands) {
    assert!(matches!(commands.heard.recv().unwrap().1, ToHost::Hello { .. }));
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
    ToHost::Running(vec![run("kovaaks")])
}

fn nobody_plays() -> ToHost {
    ToHost::Running(Vec::new())
}

fn run(game: &str) -> GameRun {
    GameRun { game: game.to_owned(), ..GameRun::default() }
}

fn saved(clip: u128) -> ToHost {
    ToHost::Saved { clip: ClipId(clip), video: format!("{clip}.mp4") }
}

/// The entry of an add-on in the tray menu.
fn picked() -> ToHost {
    let (addon, contribution) = ("lamp".to_owned(), "on".to_owned());
    ToHost::Run(Whose { addon, contribution, ..Whose::default() })
}

/// The first word starts the host; it hears who is there and which game runs, answers a question,
/// and what the add-on said in that step reached the engine before the answer.
#[test]
fn what_an_add_on_said_in_a_step_is_there_before_its_answer() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    stage.link.needs(parser());
    stage.link.tell(runs());
    stage.starts.recv().unwrap();
    let (host, heard) = up.recv().unwrap();
    let (client, hello) = next(&heard);
    assert!(matches!(hello, ToHost::Hello { who: Who::Recorder, contract: CONTRACT, .. }));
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
    stage.link.needs(parser());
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
    greet(&heard);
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
    stage.link.needs(parser());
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

/// The add-on of a game updates by itself, so its answer may be of a later version than the recorder:
/// what is new in it is passed over, what is missing is as if nobody said it, and an answer of
/// another kind is none, after which the next question is asked.
#[test]
fn an_answer_of_another_version_counts_but_for_what_is_new() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    stage.link.needs(parser());
    let code = stage.link.code(kovaaks());
    let ask = || {
        let code = Arc::clone(&code);
        thread::spawn(move || code.ask(question()))
    };
    let kill = serde_json::json!({ "kind": "kill", "time": 7, "weather": "rain" });
    let said = serde_json::json!({ "events": [kill], "wants_tomorrow": true });
    let answers = [
        serde_json::json!({ "Tomorrow": [said] }),
        serde_json::json!({ "Pushed": [[said, null], "{}"] }),
    ];
    let mut waits = ask();
    let (host, heard) = up.recv().unwrap();
    for (at, later) in answers.iter().enumerate() {
        let (client, ask_number) = asked(&heard);
        let answer = Some(Answered { ask: ask_number, result: Ok(Blob(encode(later))) });
        let step = FromHost::Step { addon: String::new(), ops: Vec::new(), answer };
        host.send(client, &step).unwrap();
        if at == 0 {
            let next = std::mem::replace(&mut waits, ask());
            assert!(matches!(next.join().unwrap(), GameAnswer::Gone(_)));
        }
    }
    let GameAnswer::Pushed(said, _) = waits.join().unwrap() else { panic!("another answer") };
    let time = Timestamp::from_hns(7);
    let (value, lead) = (0, TimeSpan::ZERO);
    let events = vec![SaidEvent { kind: "kill".to_owned(), value, lead, time }];
    assert_eq!(said, [Some(Said { events, step: Some(FIRST + 1), ..Said::default() }), None]);
}

/// An add-on that works in the background has its host without a game and without a word.
#[test]
fn an_add_on_that_works_in_the_background_has_a_host_before_any_game_runs() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    stage.link.needs(background());
    let (_host, heard) = up.recv().unwrap();
    greet(&heard);
}

/// A host that dies young is not started again at once; the end of the pause brings it back for an
/// add-on that works in the background, although nothing is said, and not once that is switched off.
#[test]
fn an_add_on_that_works_in_the_background_gets_its_host_back_after_the_pause() {
    let clock = manual();
    let (serves, up) = mpsc::channel();
    let own = Arc::clone(&clock) as Arc<dyn Clock>;
    let stage = Stage::at(own, move |name| serves.send(server(name)).unwrap());
    stage.link.needs(background());
    let (host, heard) = up.recv().unwrap();
    greet(&heard);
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
    greet(&heard);

    drop(host);
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));
    stage.link.needs(parser());
    // The line has done with that end before the time goes on, or the pause is over at once.
    stage.look();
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
    stage.link.needs(parser());
    let code = stage.link.code(kovaaks());
    let waits = thread::spawn(move || code.ask(question()));
    ignore(&heard);
    drop(leaving);

    let (host, heard) = up.recv().unwrap();
    greet(&heard);
    answer(&host, asked(&heard), Ok(GameAnswer::Silent(PollMemory::default())));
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
    stage.link.needs(listener(&[topic::GAME_ENDED, topic::CLIP_SAVED]));
    stage.link.tell(runs());
    let (host, heard) = up.recv().unwrap();
    greet(&heard);
    assert_eq!([(); 2].map(|()| next(&heard).1), [nobody_plays(), runs()]);
    drop(host);
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));

    stage.link.tell(saved(1));
    stage.link.tell(picked());
    stage.link.tell(ToHost::Running(Vec::new()));
    clock.advance(LIVES - TimeSpan::from_millis(1));
    stage.look();
    assert_eq!(stage.starts.try_iter().count(), 1, "not before the pause is over");

    clock.advance(TimeSpan::from_millis(1));
    stage.look();
    let (_host, heard) = up.recv().unwrap();
    greet(&heard);
    assert_eq!(next(&heard).1, runs());
    assert_eq!(next(&heard).1, saved(1));
    assert_eq!(next(&heard).1, picked());
    assert_eq!(next(&heard).1, ToHost::Running(Vec::new()));
    stage.look();
    stage.link.tell(saved(2));
    assert_eq!(next(&heard).1, saved(2), "each once");
}

/// Regression: with more kept than fits, the word that named the game went first, and an add-on
/// heard of clips that belonged to none.
#[test]
fn the_clips_of_a_long_evening_without_a_host_still_belong_to_their_game() {
    let clock = manual();
    let (serves, up) = mpsc::channel();
    let own = Arc::clone(&clock) as Arc<dyn Clock>;
    let stage = Stage::at(own, move |name| serves.send(server(name)).unwrap());
    stage.link.needs(listener(&[topic::GAME_ENDED, topic::CLIP_SAVED]));
    stage.link.tell(runs());
    let (host, heard) = up.recv().unwrap();
    greet(&heard);
    assert_eq!([(); 2].map(|()| next(&heard).1), [nobody_plays(), runs()]);
    drop(host);
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));

    let clip = |number: usize| saved(number as u128);
    for number in 0..=MOST_KEPT {
        stage.link.tell(clip(number));
    }
    stage.look();
    clock.advance(LIVES);
    stage.look();
    let (_host, heard) = up.recv().unwrap();
    greet(&heard);
    assert_eq!(next(&heard).1, runs());
    assert_eq!(next(&heard).1, clip(1), "the oldest clip made room");
}

/// Regression: an add-on that only shows something had a host started beside every game, with
/// all of the library read for nobody.
///
/// A game no add-on reads starts none, and neither do its clips. The host of an app that opens
/// meanwhile hears of the game all the same, since videos nobody waits for wait for its end; one
/// that ends is the app's to start again.
#[test]
fn beside_a_game_no_add_on_reads_only_a_host_that_runs_already_hears_of_it() {
    let stage = Stage::new(|_| {});
    let other = ToHost::Running(vec![run("the-finals")]);
    stage.link.needs(parser());
    stage.link.tell(other.clone());
    stage.link.tell(saved(1));
    let app = ClientId::default();
    stage.link.app_has_host(app, true);
    assert!(!stage.look());
    assert_eq!(stage.starts.try_iter().count(), 0, "nobody needs one");

    for clip in [2, 3] {
        let (host, heard) = server(&stage.name);
        stage.link.app_has_host(app, true);
        greet(&heard);
        assert_eq!(next(&heard).1, other);
        stage.link.tell(saved(clip));
        assert_eq!(next(&heard).1, saved(clip));
        assert!(stage.look(), "it stays while the game runs");
        drop(host);
        stage.is_left();
    }
    assert_eq!(stage.starts.try_iter().count(), 0, "the app starts its own");
}

/// Regression: the line went a minute after the game it was for, or after an entry of the tray menu
/// the user picked beside a game no add-on reads. What the add-on had ordered the recorder to record
/// ran on with nobody to end it, and the videos its host held back were made beside the game.
#[test]
fn a_line_that_is_there_stays_until_no_game_runs_or_no_add_on_is_on() {
    let is_over: [fn(&HostLink); 2] =
        [|link| link.tell(ToHost::Running(Vec::new())), |link| link.needs(Needs::default())];
    for ends in is_over {
        let (serves, up) = mpsc::channel();
        let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
        stage.link.needs(parser());
        let other = ToHost::Running(vec![run("the-finals")]);
        stage.link.tell(other.clone());
        stage.link.tell(picked());
        let (host, heard) = up.recv().unwrap();
        greet(&heard);
        assert_eq!(next(&heard).1, other);
        let (client, message) = next(&heard);
        assert_eq!(message, picked());
        let op = RecorderOp::SaveClip { length: None };
        let order = FromHost::Order { order: "clip".to_owned(), addon: "lamp".to_owned(), op };
        host.send(client, &order).unwrap();
        assert_eq!(stage.engine.recv().unwrap(), order);
        assert!(stage.look(), "nobody needs it, and the game runs");

        ends(&stage.link);
        assert!(!stage.look(), "then it goes");
        let silent = FromHost::Silent(String::new());
        assert_eq!(stage.engine.try_recv().unwrap(), silent, "and nothing add-ons ordered holds");
    }
}

/// Regression: a host that was about to end took the word of the clip and never read it, or none
/// came at all, and nobody was told of the clip again.
#[test]
fn a_saved_clip_goes_to_the_next_host_until_one_says_it_told_everybody() {
    let clock = manual();
    let (serves, up) = mpsc::channel();
    let own = Arc::clone(&clock) as Arc<dyn Clock>;
    let stage = Stage::at(own, move |name| serves.send(server(name)).unwrap());
    let (leaving, heard) = server(&stage.name);
    stage.link.needs(listener(&[topic::CLIP_SAVED]));
    stage.link.tell(saved(1));
    ignore(&heard);
    drop(leaving);

    let (host, heard) = up.recv().unwrap();
    greet(&heard);
    assert_eq!(next(&heard).1, nobody_plays());
    assert_eq!(next(&heard).1, saved(1), "nobody read it before");
    // The leaving one may have taken the line more than once.
    stage.engine.try_iter().for_each(drop);
    drop(host);
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));
    stage.look();
    assert_eq!(stage.starts.try_iter().count(), 1, "that one died young");

    clock.advance(LIVES);
    stage.look();
    let (host, heard) = up.recv().unwrap();
    greet(&heard);
    assert_eq!(next(&heard).1, nobody_plays());
    let (client, again) = next(&heard);
    assert_eq!(again, saved(1), "a lone clip is reason enough");
    host.send(client, &FromHost::Took(ClipId(1))).unwrap();
    // The word after it says that the line has read it.
    host.send(client, &FromHost::Release("none".to_owned())).unwrap();
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Release("none".to_owned()));
    drop(host);
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));
    clock.advance(LIVES);
    assert!(!stage.look());
    assert_eq!(stage.starts.try_iter().count(), 1, "nobody has to hear of it any more");
}

/// Regression: with nobody who listens to games, the next host heard which game ran when a clip was
/// saved, and never that another one runs by now.
#[test]
fn the_next_host_hears_at_last_which_game_runs_now() {
    let clock = manual();
    let (serves, up) = mpsc::channel();
    let own = Arc::clone(&clock) as Arc<dyn Clock>;
    let stage = Stage::at(own, move |name| serves.send(server(name)).unwrap());
    stage.link.needs(listener(&[topic::CLIP_SAVED]));
    let [first, second] = ["the-finals", "fortnite"].map(|own| ToHost::Running(vec![run(own)]));
    stage.link.tell(first.clone());
    stage.link.tell(saved(1));
    let (host, heard) = up.recv().unwrap();
    ignore(&heard);
    drop(host);
    assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));
    stage.link.tell(second.clone());
    clock.advance(LIVES);
    stage.look();

    let (_host, heard) = up.recv().unwrap();
    greet(&heard);
    assert_eq!(next(&heard).1, first);
    assert_eq!(next(&heard).1, saved(1));
    assert_eq!(next(&heard).1, second);
}

/// Regression: a host that had a clip and ended before it took it left the next one without the game
/// of that clip: it heard which one ran by then, and never of the end of the one before.
#[test]
fn a_clip_no_host_took_comes_again_between_its_game_and_that_ones_end() {
    let clock = manual();
    let (serves, up) = mpsc::channel();
    let own = Arc::clone(&clock) as Arc<dyn Clock>;
    let stage = Stage::at(own, move |name| serves.send(server(name)).unwrap());
    stage.link.needs(listener(&[topic::CLIP_SAVED]));
    let [first, second] = ["the-finals", "fortnite"].map(|own| ToHost::Running(vec![run(own)]));
    let all = [first.clone(), saved(1), second.clone()];
    stage.link.tell(first);
    stage.link.tell(saved(1));
    stage.link.tell(second);
    for _ in 0..2 {
        let (host, heard) = up.recv().unwrap();
        greet(&heard);
        assert_eq!([(); 3].map(|()| next(&heard).1), all);
        // It lived long enough that the next one starts at once.
        clock.advance(LIVES);
        drop(host);
        assert_eq!(stage.engine.recv().unwrap(), FromHost::Silent(String::new()));
    }
}

/// Regression: a recorder that came while the host still had the one before never said that no game
/// runs, for it took a host that had heard nothing of it for one that knew. The host went on beside a
/// game that was over.
#[test]
fn a_host_hears_that_no_game_runs_too() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    stage.link.needs(background());
    let (_host, heard) = up.recv().unwrap();
    greet(&heard);
    assert_eq!(next(&heard).1, nobody_plays());
}

/// Regression: the clips the recorder wrote while it ended, and any that still waited for a host, were
/// forgotten with it.
#[test]
fn the_clips_nobody_took_when_the_recorder_ends_go_to_the_first_host_of_the_next() {
    let stage = Stage::new(|_| {});
    stage.link.needs(listener(&[topic::CLIP_SAVED]));
    stage.link.tell(saved(1));
    stage.starts.recv().unwrap();
    // The host is still looked for when the last clip comes and the recorder ends.
    stage.link.tell(saved(2));
    let folder = stage.ends();

    let (serves, up) = mpsc::channel();
    let clock = Arc::new(ManualClock::default());
    let stage = Stage::after(folder, clock, move |name| serves.send(server(name)).unwrap());
    stage.link.needs(listener(&[topic::CLIP_SAVED]));
    let (host, heard) = up.recv().unwrap();
    greet(&heard);
    assert_eq!(next(&heard).1, nobody_plays());
    let again = |clip| ToHost::Saved { clip: ClipId(clip), video: String::new() };
    let (client, one) = next(&heard);
    assert_eq!([one, next(&heard).1], [again(1), again(2)]);
    let file = stage.folder.paths().untold_clips_file();
    for (clip, is_there) in [(1, true), (2, false)] {
        host.send(client, &FromHost::Took(ClipId(clip))).unwrap();
        // The word after it says that the line has read it.
        host.send(client, &FromHost::Release("none".to_owned())).unwrap();
        assert_eq!(stage.engine.recv().unwrap(), FromHost::Release("none".to_owned()));
        stage.look();
        assert_eq!(file.exists(), is_there, "after clip {clip}");
    }
}

/// Regression: the app's word of its next host came before the line had heard that the old one
/// ended, and then nobody joined the next.
#[test]
fn the_host_that_replaces_one_is_joined_although_its_word_came_first() {
    let stage = Stage::new(|_| {});
    let game = ToHost::Running(vec![run("the-finals")]);
    stage.link.needs(parser());
    stage.link.tell(game.clone());
    let (old, heard) = server(&stage.name);
    let app = ClientId::default();
    stage.link.app_has_host(app, true);
    greet(&heard);
    assert_eq!(next(&heard).1, game);

    // The next one is there by the time the line hears that the old one ended.
    let ((gone, is_gone), (serves, up)) = (mpsc::channel(), mpsc::channel());
    let (name, is_gone) = (stage.name.clone(), Mutex::new(is_gone));
    stage.link.listen(move |_| {
        is_gone.lock().unwrap().recv().unwrap();
        serves.send(server(&name)).unwrap();
        0
    });
    stage.link.app_has_host(app, true);
    assert!(stage.look(), "the line has the old one");
    drop(old);
    gone.send(()).unwrap();
    let (_host, heard) = up.recv().unwrap();
    greet(&heard);
    assert_eq!(next(&heard).1, game);

    stage.link.0.does(Do::Ended(1, "a late word".to_owned()));
    assert!(stage.look(), "of the first one, not of this one");
}

/// Game A closes, B starts, and only then A's last clip is written. An add-on that listens to clips
/// has a host started for the clip alone, which hears first that A was still there, and of A's end
/// after the clip.
#[test]
fn the_last_clip_of_a_game_is_heard_before_its_end_though_no_host_ran() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    stage.link.needs(listener(&[topic::CLIP_SAVED]));
    let (first, second) = (run("the-finals"), run("fortnite"));
    let ended = GameRun { ended: backspin_contract::clip::Time(7), ..first.clone() };
    let both = ToHost::Running(vec![second.clone(), ended]);
    stage.link.tell(ToHost::Running(vec![first]));
    stage.link.tell(both.clone());
    stage.look();
    assert_eq!(stage.starts.try_iter().count(), 0, "no clip yet");

    stage.link.tell(saved(9));
    stage.link.tell(ToHost::Running(vec![second.clone()]));
    let (_host, heard) = up.recv().unwrap();
    greet(&heard);
    assert_eq!(next(&heard).1, both);
    assert_eq!(next(&heard).1, saved(9));
    assert_eq!(next(&heard).1, ToHost::Running(vec![second]));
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
    stage.link.needs(parser());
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
    assert_eq!(started(&stage, Needs::default()), 0, "off at the start and after a reload");
    assert_eq!(started(&stage, background()), 1, "switched on");
    let _host = up.recv().unwrap();
    assert_eq!(started(&stage, background()), 0, "still on: the one that runs");
    assert_eq!(started(&stage, Needs::default()), 0, "switched off: the host ends itself");
}

/// The user picks an add-on's entry in the tray menu while no game runs: that starts the host, which
/// is asked to run it, and what the add-on says comes to the tray under its name.
#[test]
fn an_entry_of_the_tray_menu_starts_the_host_and_its_word_comes_back() {
    let (serves, up) = mpsc::channel();
    let stage = Stage::new(move |name| serves.send(server(name)).unwrap());
    let (says, said) = mpsc::channel();
    stage.link.tells(move |balloon| says.send(balloon).unwrap());
    stage.link.needs(parser());
    stage.link.tell(picked());
    stage.starts.recv().unwrap();
    let (host, heard) = up.recv().unwrap();
    let client = loop {
        if let (client, message @ ToHost::Run(_)) = next(&heard) {
            assert_eq!(message, picked());
            break client;
        }
    };
    let (from, text) = ("Lamp".to_owned(), "The lamp is on.".to_owned());
    host.send(client, &FromHost::Say { from, text, is_warning: false }).unwrap();
    let Balloon { title, text, is_warning } = said.recv().unwrap();
    assert_eq!((title.as_str(), text.as_str(), is_warning), ("Lamp", "The lamp is on.", false));
}
