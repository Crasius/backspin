//! Match reports (`bsp_model::game::GameSource::MatchReport`): a game's publisher states
//! the player's moments of a match after it ended, and the recorder cuts that match's auto clips
//! then from the replay buffer. This module is the machinery, the same for every game; a game's
//! crate brings its `bsp_integration::ReportDef`: the provider, its hosts and the pure steps of
//! one attempt. No game is named here.
//!
//! - **One thread per finished match** ([`ReportThread`], named `report <game>`), started by the
//!   engine when the game's live source says a match is over. It is no pipeline thread (PL-01):
//!   it sleeps on its sockets but for one parse, and nothing on the frame path waits for it. It
//!   sets no priority of its own: the recorder's process runs in the below-normal class.
//! - **An attempt** runs the game's fetch over the I/O of module `io` (a file below a known
//!   folder, one loopback GET, HTTPS GETs to the declared hosts; every call checked before
//!   anything is opened). Each attempt runs every step again, so no credential outlives it.
//! - **The schedule** (module `schedule`, a pure function): a report that is not there yet is
//!   tried again after 2, 4, 8, 16 and 32 s, refused credentials once more at once, a busy
//!   provider after one wait; anything else is final.
//! - **Stop.** The waits between attempts are a wait on the stop channel: [`ReportThread::stop`]
//!   ends the thread between two attempts and returns at once, and an attempt in flight ends by
//!   its timeouts (module `net`). The owner of the thread never waits for a running one: it
//!   joins it once [`ReportThread::is_finished`]. A stopped thread hands over nothing.
//! - **The result** ([`ReportUpdate`]) is handed to the sink once: the report, cut to its bounds
//!   ([`bounds`]), or why there is none ([`NoReport`]), with the notes the I/O made for the log.
//!   The sink must not drop it (the engine sends it with a blocking send).
//! - **Alignment and replay** (module [`replay`], pure): the report's clock on the engine's, and
//!   the report's events and rounds through a trigger policy of their own into clip requests.
//! - **No secret in any text** (module `io`, Texts) and **no panic path**: every file of this
//!   module warns on indexing, nothing unwraps or expects, every size is capped before it is
//!   used and every report time is bounded before any arithmetic. A panic on this thread would
//!   end the recorder and its replay buffer (release builds abort).

pub mod bounds;
mod io;
mod net;
pub mod replay;
pub mod schedule;

use std::io as std_io;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_integration::{
    GameAnswer, GameAsk, GameCode, HeaderValue, LogQuery, MatchReport, Reach, Reached, ReportDef,
    ReportError, ReportIo, Secret,
};
use bsp_model::game::GameId;

use self::io::Machinery;
pub use self::io::{MAX_FILE, MAX_HEADER_VALUE, MAX_HEADERS, MAX_PATH_PARTS, MAX_URL_PATH};
pub use self::schedule::NoReport;
use self::schedule::{Next, Schedule};

/// The most steps one attempt takes (our own number: VALORANT's takes three).
const MAX_STEPS: usize = 16;

/// What a fetch thread hands its sink, once (module doc, The result).
#[derive(Debug)]
pub struct ReportUpdate {
    pub game: GameId,
    /// The report as the game's fetch made it, its kinds by their ids, or why the match has none.
    pub outcome: Result<MatchReport<String>, NoReport>,
    /// How many attempts ran.
    pub attempts: u32,
    /// What the I/O noted for the recorder's log: kinds of failures, no content (module `io`,
    /// Texts).
    pub notes: Vec<String>,
}

/// A running fetch of one match's report (module doc).
pub struct ReportThread {
    game: GameId,
    /// Dropped to stop the thread: the closed channel ends its wait between attempts.
    stop: Option<Sender<()>>,
    /// Stopped too, so an attempt waits for no answer any more.
    code: Option<Arc<dyn GameCode>>,
    thread: JoinHandle<()>,
}

impl ReportThread {
    /// Fetches the report of the match `query` describes with `game`'s `def` and `code` and hands
    /// the result to `sink`.
    pub fn start(
        game: GameId,
        def: &'static ReportDef,
        code: Arc<dyn GameCode>,
        query: LogQuery,
        sink: impl FnOnce(ReportUpdate) + Send + 'static,
    ) -> std_io::Result<Self> {
        let mut io = Machinery::new(def);
        let asked = Arc::clone(&code);
        let attempt = move || {
            let fetched = fetch(&*asked, &mut io, &query);
            (fetched, io.take_notes())
        };
        let thread = Self::spawn(game, attempt, sink)?;
        Ok(Self { code: Some(code), ..thread })
    }

    /// Runs `attempt` by the schedule on a thread of its own; [`ReportThread::start`] passes the
    /// game's fetch over the machinery's I/O, the tests one of their own.
    fn spawn(
        game: GameId,
        attempt: impl FnMut() -> (Result<MatchReport<String>, ReportError>, Vec<String>)
        + Send
        + 'static,
        sink: impl FnOnce(ReportUpdate) + Send + 'static,
    ) -> std_io::Result<Self> {
        let (stop, stopped) = mpsc::channel::<()>();
        let wait = move |span: Duration| {
            matches!(stopped.recv_timeout(span), Err(RecvTimeoutError::Timeout))
        };
        let thread_game = game.clone();
        let thread =
            thread::Builder::new().name(format!("report {}", game.as_str())).spawn(move || {
                if let Some(update) = run(thread_game, attempt, wait) {
                    sink(update);
                }
            })?;
        Ok(Self { game, stop: Some(stop), code: None, thread })
    }

    /// The game whose match it fetches.
    pub fn game(&self) -> &GameId {
        &self.game
    }

    /// Asks the thread to end before its next attempt and returns at once (module doc, Stop).
    pub fn stop(&mut self) {
        self.stop = None;
        self.code.iter().for_each(|code| code.stop());
    }

    /// Whether the thread ended: with its result handed over, or stopped.
    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    /// Stops the thread if [`ReportThread::stop`] did not and waits until it ended; at once
    /// when [`ReportThread::is_finished`].
    pub fn join(mut self) {
        self.stop();
        let Self { thread, .. } = self;
        // An error is a panic of the sink on the fetch thread, already reported there.
        let _sink_panicked = thread.join();
    }
}

/// One attempt: the game's code names each step it needs (`bsp_integration::GameAnswer::Reach`),
/// `io` makes it, and the code is asked again with all it got. What the steps got, credentials
/// among it, lives for this one attempt. Without an answer of the code the next attempt of the
/// schedule asks again.
fn fetch(
    code: &dyn GameCode,
    io: &mut dyn ReportIo,
    query: &LogQuery,
) -> Result<MatchReport<String>, ReportError> {
    let mut got = Vec::new();
    for _ in 0..=MAX_STEPS {
        match code.ask(GameAsk::Report { of: query.clone(), got: got.clone() }) {
            GameAnswer::Reach(step) => got.push(reached(io, step)),
            GameAnswer::Report(report) => return report,
            _ => break,
        }
    }
    Err(ReportError::NotYet)
}

fn reached(io: &mut dyn ReportIo, step: Reach) -> Reached {
    match step {
        Reach::File { root, path } => {
            let path: Vec<&str> = path.iter().map(String::as_str).collect();
            Reached::File(io.read_file(root, &path))
        }
        Reach::Loopback { port, path, header: (name, value) } => {
            let body = io.loopback_get(port, &path, (&name, &Secret::new(value)));
            Reached::Loopback(body.map(|body| String::from_utf8_lossy(&body).into_owned()))
        }
        Reach::Https { host, path, headers } => {
            let headers: Vec<_> =
                headers.into_iter().map(|(name, value)| (name, Secret::new(value))).collect();
            let sent: Vec<(&str, HeaderValue<'_>)> = headers
                .iter()
                .map(|(name, value)| (name.as_str(), HeaderValue::Secret(value)))
                .collect();
            Reached::Https(io.get(&host, &path, &sent))
        }
    }
}

/// Runs `attempt` until it returns a report or the schedule gives up; `wait` sleeps between two
/// attempts and says whether to go on. `None` when it was stopped (module doc, Stop).
fn run(
    game: GameId,
    mut attempt: impl FnMut() -> (Result<MatchReport<String>, ReportError>, Vec<String>),
    mut wait: impl FnMut(Duration) -> bool,
) -> Option<ReportUpdate> {
    let mut schedule = Schedule::default();
    let mut notes = Vec::new();
    let mut attempts = 0_u32;
    let outcome = loop {
        attempts = attempts.saturating_add(1);
        let (fetched, said) = attempt();
        notes.extend(said);
        let error = match fetched {
            Ok(report) => break Ok(report),
            Err(error) => error,
        };
        match schedule.after(error) {
            Next::Final(why) => break Err(why),
            Next::Retry(span) => {
                if !wait(span) {
                    return None;
                }
            }
        }
    };
    Some(ReportUpdate { game, outcome, attempts, notes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> GameId {
        GameId::new("test-game")
    }

    #[test]
    fn the_attempts_follow_the_schedule_until_a_report_or_the_final_reason() {
        let script = vec![
            (Err(ReportError::NotYet), vec!["first".to_owned()]),
            (Err(ReportError::Denied), Vec::new()),
            (Err(ReportError::Busy(Some(3))), vec!["third".to_owned()]),
            (Ok(MatchReport::default()), Vec::new()),
        ];
        let mut script = script.into_iter();
        let mut waits = Vec::new();
        let update = run(
            game(),
            || script.next().unwrap(),
            |span| {
                waits.push(span.as_secs());
                true
            },
        )
        .expect("not stopped");
        assert_eq!(update.outcome, Ok(MatchReport::default()));
        assert_eq!((update.attempts, waits), (4, vec![2, 0, 3]));
        assert_eq!(update.notes, ["first", "third"]);

        let never = || (Err(ReportError::NotYet), Vec::new());
        let update = run(game(), never, |_| true).expect("not stopped");
        assert_eq!((update.outcome, update.attempts), (Err(NoReport::NotInTime), 6));
        let failed = || (Err(ReportError::Failed("The client is not running".to_owned())), vec![]);
        let update = run(game(), failed, |_| panic!("a final failure waits for nothing")).unwrap();
        let reason = NoReport::Failed("The client is not running".to_owned());
        assert_eq!((update.outcome, update.attempts), (Err(reason), 1));
    }

    #[test]
    fn a_stop_between_two_attempts_ends_the_thread_without_a_result() {
        let (entered, attempted) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let attempt = move || {
            entered.send(()).unwrap();
            // The first attempt stays in flight until the test has stopped the thread, so the
            // wait for the second one starts with the stop already set.
            let _released = released.recv();
            (Err(ReportError::NotYet), Vec::new())
        };
        let (results, handed) = mpsc::channel();
        let sink = move |update: ReportUpdate| results.send(update).unwrap();
        let mut thread = ReportThread::spawn(game(), attempt, sink).unwrap();
        attempted.recv().unwrap();
        thread.stop();
        release.send(()).unwrap();
        // The attempt asks for a retry after 2 s; the stop ends that wait at once.
        thread.join();
        assert!(handed.recv().is_err(), "a stopped fetch hands over nothing");
        assert!(attempted.recv().is_err(), "and no second attempt ran");
    }

    #[test]
    fn a_thread_hands_its_result_over_once_and_ends() {
        let (results, handed) = mpsc::channel();
        let sink = move |update: ReportUpdate| results.send(update).unwrap();
        let attempt = || (Ok(MatchReport::default()), vec!["noted".to_owned()]);
        let thread = ReportThread::spawn(game(), attempt, sink).unwrap();
        let update = handed.recv().unwrap();
        assert_eq!((update.game, update.attempts), (game(), 1));
        assert_eq!(update.notes, ["noted"]);
        thread.join();
    }
}
