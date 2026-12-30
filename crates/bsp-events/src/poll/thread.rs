//! One poll thread per running poll source: it runs its game's round over the client once a second
//! and hands what the game's code says of it to a sink. It is no pipeline thread (PL-01): it may
//! block on its socket and on the game's code, and nothing on the frame path waits for it.
//!
//! - **A round** gets what the round before read, asks the game's code
//!   (`bsp_integration::GameAsk::Round`), gets each body it names beyond that and asks again, until
//!   the code says what the round meant, at the time the last body came. It gets [`MAX_GETS`] bodies
//!   at most, with those of the round before (our own number). One that reads the same as the one
//!   before is one question, and one that ended at the limit without its answer leaves the next
//!   one nothing to get ahead: what it read may be the very reason. The thread keeps what the code
//!   has to know the next time
//!   (`bsp_integration::PollMemory`): nothing when it starts, and it has the code start over when
//!   the API went silent, so the next match begins with a baseline.
//! - **No answer.** A code that is gone is no news of the game: the round counts as if it had not
//!   been, and the next one goes on from the same memory.
//! - **Rate.** One round per second, counted from the end of the round before, so a slow API
//!   never stacks rounds (our own budget: the trigger policy's clips are seconds long, and a
//!   round costs the game two small JSON answers over a kept connection).
//! - **States.** Before a match loads, the game's API refuses connections; that is quiet. The
//!   sink gets [`PollUpdate::Answering`] at the first round that returns data,
//!   [`PollUpdate::Silent`] at the first round that does not after that, and
//!   [`PollUpdate::Failed`] once for a failure that is not a missing API (a certificate that is
//!   not the pinned root's, a malformed response) until a round succeeds again. A status other
//!   than 200 counts as not answering: the API is up but has no data yet \[untested\]. After a
//!   round that failed in any way the thread drops the connection, so the next round connects
//!   again.
//! - **Stop.** [`PollThread::stop`] closes the channel the thread waits on between rounds and
//!   returns at once: it never waits for a round in flight, which ends first, bounded by the
//!   client's timeouts (module `client`: a 500 ms connect, 1 s per read or write, one resend of
//!   a stale request), seconds at worst. [`PollThread::is_finished`] tells when the thread
//!   ended, and [`PollThread::join`] waits for that and returns the final counters, at once
//!   after it ended. The owner of the threads decides when to join and keeps one thread per game
//!   (the engine's `poll::Polls`). A dropped thread is stopped the same way and ends on its own.
//! - **Counters** of rounds and their outcomes are in [`PollStats`].

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_i18n::t;
use bsp_integration::{
    GameAnswer, GameAsk, GameCode, LoopbackGet, PollDef, PollMemory, RoundError, Said,
};
use bsp_model::game::GameId;
use bsp_model::time::Timestamp;

use crate::poll::client::{ApiClient, Timeouts};
use crate::poll::payload::PollUpdate;
use crate::poll::verify::PinnedRoot;

/// The wait between two rounds (module doc, Rate; our own number).
pub const POLL_EVERY: Duration = Duration::from_secs(1);
/// The most bodies one round gets (module doc, A round).
const MAX_GETS: usize = 16;

#[derive(Debug, thiserror::Error)]
pub enum PollError {
    #[error("{}", t!("poll.tls_setup", error = .0.to_string()))]
    Tls(#[source] rustls::Error),
    #[error("{}", t!("poll.thread", error = .0.to_string()))]
    Thread(#[source] io::Error),
}

/// Counters since the thread started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PollStats {
    pub rounds: u64,
    /// Rounds that returned data.
    pub answered: u64,
    /// Rounds the API did not answer or answered without data (module doc, States).
    pub unanswered: u64,
    /// Rounds that failed otherwise.
    pub failed: u64,
}

#[derive(Default)]
struct Counters {
    rounds: AtomicU64,
    answered: AtomicU64,
    unanswered: AtomicU64,
    failed: AtomicU64,
}

impl Counters {
    fn snapshot(&self) -> PollStats {
        let read = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        PollStats {
            rounds: read(&self.rounds),
            answered: read(&self.answered),
            unanswered: read(&self.unanswered),
            failed: read(&self.failed),
        }
    }
}

/// What came of a round: what the code says and when its last body came; `None` without an answer
/// of the code (module doc, No answer).
type Round = Result<Option<(Said, Timestamp)>, RoundError>;

/// How the last round went, for the state changes the sink hears of.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Link {
    Waiting,
    Answering,
    Failing,
}

/// A running poll thread (module doc, Stop).
pub struct PollThread {
    game: GameId,
    counters: Arc<Counters>,
    /// Dropped to stop the thread: the closed channel ends its wait between rounds.
    stop: Option<Sender<()>>,
    /// Stopped too, so the round in flight waits for no answer any more.
    code: Option<Arc<dyn GameCode>>,
    thread: JoinHandle<()>,
}

impl PollThread {
    /// Polls `game`'s API `def` once a second (module doc), asks its `code` what each round means
    /// and hands every update to `sink`; `now` is the engine's clock. `arrive` gives a mark of each
    /// round as it begins, which goes to the sink with what the code says of the round, or is
    /// dropped when it says nothing: so the engine knows that something is on its way.
    pub fn start<M: Send + 'static>(
        game: GameId,
        def: &PollDef,
        code: Arc<dyn GameCode>,
        (now, arrive): (impl Fn() -> Timestamp + Send + 'static, impl Fn() -> M + Send + 'static),
        mut sink: impl FnMut(PollUpdate, Option<M>) + Send + 'static,
    ) -> Result<Self, PollError> {
        let root = PinnedRoot::from_pem(def.root_pem).map_err(PollError::Tls)?;
        let mut client =
            ApiClient::new(def.port, root, Timeouts::LOOPBACK).map_err(PollError::Tls)?;
        let asked = Arc::clone(&code);
        let mut memory = PollMemory::default();
        let went_silent = Arc::new(AtomicBool::new(false));
        let is_silent = Arc::clone(&went_silent);
        let mark = Arc::new(Mutex::new(None));
        let marked = Arc::clone(&mark);
        let read = move || {
            *marked.lock().unwrap_or_else(PoisonError::into_inner) = Some(arrive());
            let is_ready = !is_silent.load(Ordering::Relaxed)
                || started_over(&*asked, &mut memory, &is_silent);
            let said =
                if is_ready { round(&*asked, &mut memory, &mut client, &now) } else { Ok(None) };
            if said.is_err() {
                // The server may have restarted with the next match (module doc, States).
                client.disconnect();
            }
            if !matches!(said, Ok(Some(_))) {
                marked.lock().unwrap_or_else(PoisonError::into_inner).take();
            }
            said
        };
        let heard = move |update: PollUpdate| {
            let mark = match update {
                PollUpdate::Said(..) => mark.lock().unwrap_or_else(PoisonError::into_inner).take(),
                PollUpdate::Silent(_) => {
                    went_silent.store(true, Ordering::Relaxed);
                    None
                }
                _ => None,
            };
            sink(update, mark);
        };
        let thread = Self::spawn(game, read, heard)?;
        Ok(Self { code: Some(code), ..thread })
    }

    /// Runs `round` once a second on a thread of its own; [`PollThread::start`] passes the game's
    /// round over the client, the tests one of their own.
    fn spawn(
        game: GameId,
        round: impl FnMut() -> Round + Send + 'static,
        sink: impl FnMut(PollUpdate) + Send + 'static,
    ) -> Result<Self, PollError> {
        let counters = Arc::new(Counters::default());
        let (stop, stopped) = mpsc::channel::<()>();
        let thread_counters = Arc::clone(&counters);
        let wait =
            move || matches!(stopped.recv_timeout(POLL_EVERY), Err(RecvTimeoutError::Timeout));
        let name = format!("poll {}", game.as_str());
        let thread_game = game.clone();
        let thread = thread::Builder::new()
            .name(name)
            .spawn(move || run(&thread_game, round, wait, &thread_counters, sink))
            .map_err(PollError::Thread)?;
        Ok(Self { game, counters, stop: Some(stop), code: None, thread })
    }

    /// The game whose API it polls.
    pub fn game(&self) -> &GameId {
        &self.game
    }

    pub fn stats(&self) -> PollStats {
        self.counters.snapshot()
    }

    /// Asks the thread to end after its round in flight and returns at once (module doc, Stop).
    pub fn stop(&mut self) {
        self.stop = None;
        self.code.iter().for_each(|code| code.stop());
    }

    /// Whether the thread ended: after [`PollThread::stop`], once its round in flight returned.
    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    /// Stops the thread if [`PollThread::stop`] did not, waits until it ended and returns its
    /// final counters; at once when [`PollThread::is_finished`].
    pub fn join(mut self) -> PollStats {
        self.stop();
        let Self { counters, thread, .. } = self;
        // An error is a panic of the sink on the poll thread, already reported there.
        let _sink_panicked = thread.join();
        counters.snapshot()
    }
}

/// One round (module doc, A round) from `memory`, which follows it.
fn round(
    code: &dyn GameCode,
    memory: &mut PollMemory,
    api: &mut dyn LoopbackGet,
    now: &impl Fn() -> Timestamp,
) -> Round {
    let mut got = Vec::new();
    let mut left = MAX_GETS;
    for path in memory.reads.iter().take(MAX_GETS) {
        left -= 1;
        let body = body_of(api, path);
        let is_there = body.is_ok();
        got.push((path.clone(), body));
        // The code sees that; an API that is gone is asked once a round.
        if !is_there {
            break;
        }
    }
    loop {
        let at = now();
        match code.ask(GameAsk::Round { got: got.clone(), at, memory: memory.clone() }) {
            GameAnswer::Get(path) if left > 0 => {
                left -= 1;
                let body = body_of(api, &path);
                got.push((path, body));
            }
            GameAnswer::Said(said, kept) => {
                *memory = kept;
                return Ok(Some((said, at)));
            }
            GameAnswer::NoRound(error, kept) => {
                *memory = kept;
                return Err(error);
            }
            GameAnswer::Get(_) => {
                memory.reads.clear();
                return Ok(None);
            }
            _ => return Ok(None),
        }
    }
}

fn body_of(api: &mut dyn LoopbackGet, path: &str) -> Result<String, RoundError> {
    api.get(path).map(|body| String::from_utf8_lossy(body).into_owned())
}

/// Has the code start over after the API went silent (`is_silent`); false without an answer.
fn started_over(code: &dyn GameCode, memory: &mut PollMemory, is_silent: &AtomicBool) -> bool {
    let GameAnswer::Silent(anew) = code.ask(GameAsk::Silent(memory.clone())) else { return false };
    *memory = anew;
    is_silent.store(false, Ordering::Relaxed);
    true
}

/// Runs `round` until `wait`, called between rounds, says to stop (module doc, States).
fn run(
    game: &GameId,
    mut round: impl FnMut() -> Round,
    mut wait: impl FnMut() -> bool,
    counters: &Counters,
    mut sink: impl FnMut(PollUpdate),
) {
    let bump = |counter: &AtomicU64| counter.fetch_add(1, Ordering::Relaxed);
    let mut link = Link::Waiting;
    loop {
        bump(&counters.rounds);
        match round() {
            Ok(None) => {}
            Ok(Some((said, at))) => {
                bump(&counters.answered);
                if link != Link::Answering {
                    sink(PollUpdate::Answering(game.clone()));
                }
                link = Link::Answering;
                sink(PollUpdate::Said(game.clone(), said, at));
            }
            Err(RoundError::NotAnswering | RoundError::Pending) => {
                bump(&counters.unanswered);
                if link == Link::Answering {
                    sink(PollUpdate::Silent(game.clone()));
                }
                link = Link::Waiting;
            }
            Err(RoundError::Failed(reason)) => {
                bump(&counters.failed);
                if link != Link::Failing {
                    sink(PollUpdate::Failed(game.clone(), reason));
                }
                link = Link::Failing;
            }
        }
        if !wait() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use bsp_model::clip::FacetKind;

    use super::*;

    /// Gives its answers in their order and keeps what it was asked, in words.
    struct Scripted(Mutex<(VecDeque<GameAnswer>, Vec<String>)>);

    impl GameCode for Scripted {
        fn ask(&self, ask: GameAsk) -> GameAnswer {
            let GameAsk::Round { got, at, .. } = ask else { panic!("{ask:?}") };
            let got: Vec<_> = got.iter().map(|(path, body)| format!("{path}={body:?}")).collect();
            let (answers, asked) = &mut *self.0.lock().unwrap();
            asked.push(format!("{} {}", at.as_hns(), got.join(" ")));
            answers.pop_front().unwrap()
        }
    }

    /// Counts what is asked of it.
    #[derive(Default)]
    struct Api(usize);

    impl LoopbackGet for Api {
        fn get(&mut self, path: &str) -> Result<&[u8], RoundError> {
            self.0 += 1;
            if path == "/a" { Ok(b"1") } else { Err(RoundError::NotAnswering) }
        }
    }

    /// The code gets each body it names, a missing one as such, with the time it came; an add-on
    /// that ended is no news of the game, and one that never has enough ends the round.
    #[test]
    fn a_round_gets_what_the_code_names_until_it_says_what_it_meant() {
        let get = |path: &str| GameAnswer::Get(path.to_owned());
        let ask = |answers: Vec<GameAnswer>| {
            let code = Scripted(Mutex::new((answers.into(), Vec::new())));
            let clock = std::cell::Cell::new(0);
            let now = || {
                clock.set(clock.get() + 1);
                Timestamp::from_hns(clock.get())
            };
            let said = round(&code, &mut PollMemory::default(), &mut Api::default(), &now);
            (said, code.0.into_inner().unwrap().1)
        };
        let last = GameAnswer::Said(data("one"), PollMemory::default());
        let (said, asked) = ask(vec![get("/a"), get("/b"), last]);
        assert_eq!(said, Ok(Some((data("one"), Timestamp::from_hns(3)))));
        assert_eq!(asked, ["1 ", r#"2 /a=Ok("1")"#, r#"3 /a=Ok("1") /b=Err(NotAnswering)"#]);
        let (said, _) = ask(vec![GameAnswer::Gone("it ended".to_owned())]);
        assert_eq!(said, Ok(None));
        let (said, asked) = ask(vec![get("/a"); 100]);
        assert!(said == Ok(None) && asked.len() == MAX_GETS + 1);
    }

    /// What the round before read is there with the first question; behind a body that is missing
    /// nothing more is asked of the API.
    #[test]
    fn a_round_like_the_one_before_is_one_question() {
        let mut memory =
            PollMemory { reads: vec!["/a".into(), "/a".into()], ..PollMemory::default() };
        let last = GameAnswer::Said(data("one"), PollMemory::default());
        let code = Scripted(Mutex::new((vec![last].into(), Vec::new())));
        let now = || Timestamp::from_hns(7);
        let said = round(&code, &mut memory, &mut Api::default(), &now);
        assert_eq!(said, Ok(Some((data("one"), Timestamp::from_hns(7)))));
        assert_eq!(code.0.into_inner().unwrap().1, [r#"7 /a=Ok("1") /a=Ok("1")"#]);

        let mut memory =
            PollMemory { reads: vec!["/b".into(), "/a".into()], ..PollMemory::default() };
        let none = GameAnswer::NoRound(RoundError::NotAnswering, PollMemory::default());
        let code = Scripted(Mutex::new((vec![none].into(), Vec::new())));
        let mut api = Api::default();
        assert_eq!(round(&code, &mut memory, &mut api, &now), Err(RoundError::NotAnswering));
        assert_eq!(code.0.into_inner().unwrap().1, ["7 /b=Err(NotAnswering)"]);
        assert_eq!(api.0, 1);
    }

    /// Regression: what the round before read was got on top of what a round may get, and one more
    /// body was got that no question had in it.
    #[test]
    fn a_round_gets_so_many_bodies_and_no_more() {
        for (remembered, asks) in [(0, MAX_GETS + 1), (3, MAX_GETS - 2), (MAX_GETS + 9, 1)] {
            let reads = vec!["/a".to_owned(); remembered];
            let mut memory = PollMemory { reads, ..PollMemory::default() };
            let get = GameAnswer::Get("/a".to_owned());
            let code = Scripted(Mutex::new((vec![get; 100].into(), Vec::new())));
            let mut api = Api::default();
            assert_eq!(round(&code, &mut memory, &mut api, &Timestamp::default), Ok(None));
            assert_eq!(api.0, MAX_GETS, "{remembered} remembered");
            let asked = code.0.into_inner().unwrap().1;
            assert_eq!(asked.len(), asks, "it hears the last body too");
        }
    }

    /// Regression: a round that wanted one path more than fits got the same paths ahead the next time
    /// and every time after, and never said a thing.
    #[test]
    fn a_round_at_its_limit_leaves_the_next_one_room() {
        let reads = vec!["/a".to_owned(); MAX_GETS];
        let mut memory = PollMemory { reads, ..PollMemory::default() };
        let get = || GameAnswer::Get("/a".to_owned());
        let last = GameAnswer::Said(data("one"), PollMemory::default());
        let code = Scripted(Mutex::new((vec![get(), get(), last].into(), Vec::new())));
        let now = Timestamp::default;
        assert_eq!(round(&code, &mut memory, &mut Api::default(), &now), Ok(None), "no room");
        let mut api = Api::default();
        let said = round(&code, &mut memory, &mut api, &now);
        assert_eq!(said, Ok(Some((data("one"), Timestamp::default()))));
        assert_eq!(api.0, 1, "only what it asked for");
    }

    /// What a round said of the match `map`.
    fn data(map: &str) -> Said {
        Said { facets: vec![(FacetKind::Map, map.to_owned())], ..Said::default() }
    }

    /// An update in words, for the comparison: a round by its map.
    fn said(update: &PollUpdate) -> String {
        match update {
            PollUpdate::Answering(game) => format!("{} answering", game.as_str()),
            PollUpdate::Silent(game) => format!("{} silent", game.as_str()),
            PollUpdate::Failed(game, reason) => format!("{} failed: {reason}", game.as_str()),
            PollUpdate::Said(game, said, _) => {
                format!("{} {}", game.as_str(), said.facet(FacetKind::Map).unwrap())
            }
        }
    }

    #[test]
    fn the_sink_hears_when_the_api_comes_goes_and_fails_once_each() {
        let game = GameId::new("league-of-legends");
        let data = |map| Ok(Some((data(map), Timestamp::default())));
        let missing = || Err(RoundError::NotAnswering);
        let malformed = || Err(RoundError::Failed("malformed".to_owned()));
        let script = vec![
            missing(),
            missing(),
            data("one"),
            data("two"),
            missing(),
            malformed(),
            malformed(),
            data("three"),
        ];
        let mut left = script.len();
        let mut script = script.into_iter();
        let mut updates = Vec::new();
        let counters = Counters::default();
        let wait = || {
            left -= 1;
            left > 0
        };
        run(
            &game,
            || script.next().unwrap(),
            wait,
            &counters,
            |update| updates.push(said(&update)),
        );

        let expected = [
            "league-of-legends answering",
            "league-of-legends one",
            "league-of-legends two",
            "league-of-legends silent",
            "league-of-legends failed: malformed",
            "league-of-legends answering",
            "league-of-legends three",
        ];
        assert_eq!(updates, expected, "quiet until it answers, then each change once");
        let stats = |c: &AtomicU64| c.load(Ordering::Relaxed);
        let counted =
            [&counters.rounds, &counters.answered, &counters.unanswered, &counters.failed];
        assert_eq!(counted.map(stats), [8, 3, 3, 2]);
    }

    #[test]
    fn a_stop_returns_while_a_round_is_in_flight_and_the_thread_ends_after_that_round() {
        let (entered, in_flight) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let round = move || {
            entered.send(()).unwrap();
            // The round in flight returns only when the test lets it.
            released.recv().unwrap();
            Err(RoundError::NotAnswering)
        };
        let game = GameId::new("league-of-legends");
        let mut thread = PollThread::spawn(game, round, |_| {}).unwrap();
        in_flight.recv().unwrap();
        // A stop that waited for the round would never get to the release below.
        thread.stop();
        release.send(()).unwrap();
        let last = PollStats { rounds: 1, answered: 0, unanswered: 1, failed: 0 };
        assert_eq!(thread.join(), last, "the round in flight ends, and no other starts");
    }
}
