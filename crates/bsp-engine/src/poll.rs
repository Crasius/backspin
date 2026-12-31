//! The games' poll sources (`GameSource::LocalApiPoll`) on the control thread: one
//! `bsp_events::poll::PollThread` per running game that polls (each run's game, whichever
//! holds the capture), and the games' trackers.
//!
//! - **When.** While a run of the game exists and the game has the source and is not in
//!   `auto_clips.disabled_games` ([`runs_for`]). The control thread follows after every change of
//!   the runs, the catalog or the settings ([`Polls::follow`]): a newly wanted thread
//!   starts with its tracker reset, so its first snapshot is a baseline; a thread that cannot
//!   start is tried again at the next change. No code keys on a game's id: the API, its round and
//!   its tracker come from the game's integration (`bsp_integration::PollDef`, [`wanted`]).
//! - **Stop.** A thread no longer wanted is asked to stop and set aside; `follow` never waits
//!   for its round in flight, which may take seconds while the game is up (the client's
//!   timeouts, `bsp_events::poll`), so the user's switch never holds the control thread. The
//!   control thread joins a stopped thread once it ended ([`Polls::reap`], on its wakes while
//!   one is ending), and waits for the stopped threads only at shutdown ([`Polls::stop`]).
//! - **One thread per game.** A game whose stopped thread has not ended yet does not start a
//!   second one beside it: `follow` leaves it out, and the wake that reaps the old thread
//!   follows again, which starts the new one. Two threads of one game would poll it twice and
//!   feed one tracker from both.
//! - **Not a pipeline thread.** A poll thread may block on its socket. Its sink stamps each update
//!   with the clock on arrival and hands it to the bounded control channel with `try_send`; a
//!   full channel drops the update, logged with the game's label. One round a second
//!   (`bsp_events::poll::POLL_EVERY`, our own budget).
//! - **Updates** ([`Polls::take`]). The game's code says what each round meant, and the control
//!   thread routes the events like push events (`control::clips`). The log names the source by its
//!   label ("League of Legends integration") once when the API first answers and once when it
//!   stops answering; the tracker resets then, so the next match starts with a baseline. Before a
//!   match loads the API refuses connections, which is quiet. A failure that is not a missing API
//!   (a certificate that is not the pinned root's, a malformed response) and a thread that cannot
//!   start are a `CommandFailed` under the label, as a push integration's failures are; no
//!   health issue.
//! - **Seen** ([`Polls::seen`], for `control::sources::integrations`): per game the arrival of its last
//!   answer while it answers, cleared when it goes silent, and its failure (a thread that cannot
//!   start, a round that failed) until the next answer. A follow drops the games no longer
//!   wanted, and a thread's start begins its game afresh.
//! - **Statistics.** A joined thread's counters (`PollStats`) go to the log under the label.
//! - **Tests.** [`Polls`] drives its threads through [`PollWorker`], so the tests run it with
//!   fake threads: no test dials the game's port.

use std::collections::BTreeMap;

use bsp_events::poll::{PollError, PollStats, PollThread, PollUpdate};
use bsp_integration::{Game, PollDef, Said};
use bsp_model::clip::FacetKind;
use bsp_model::event::Event;
use bsp_model::game::{GameId, GameProfile, GameSource};
use bsp_model::settings::AutoClipSettings;
use bsp_model::time::Timestamp;

/// Whether `game`'s poll source runs (module doc, When).
pub(crate) fn runs_for(game: &GameProfile, auto_clips: &AutoClipSettings) -> bool {
    game.has_source(GameSource::LocalApiPoll) && !auto_clips.disabled_games.contains(&game.id)
}

/// The games whose poll threads run for a run of `game`: its own integration, when it polls and
/// runs.
pub(crate) fn wanted(
    game: Option<&GameProfile>,
    auto_clips: &AutoClipSettings,
) -> Vec<&'static Game> {
    let Some(game) = game.filter(|game| runs_for(game, auto_clips)) else { return Vec::new() };
    bsp_games::by_id(&game.id)
        .filter(|integration| integration.poll.is_some())
        .into_iter()
        .collect()
}

/// "League of Legends integration": what a poll game's failures and log lines are reported under.
pub(crate) fn label(game: &GameId) -> String {
    let name = bsp_games::by_id(game).map_or(game.as_str(), |integration| integration.name);
    GameSource::LocalApiPoll.label(name)
}

/// What [`Polls`] needs of a poll thread: [`PollThread`] in the recorder (module doc, Tests).
pub(crate) trait PollWorker {
    /// The game whose API it polls.
    fn game(&self) -> &GameId;
    /// Asks the thread to end after its round in flight; returns at once.
    fn stop(&mut self);
    fn is_finished(&self) -> bool;
    /// Waits until the thread ended; its final counters.
    fn join(self) -> PollStats;
}

impl PollWorker for PollThread {
    fn game(&self) -> &GameId {
        PollThread::game(self)
    }

    fn stop(&mut self) {
        PollThread::stop(self);
    }

    fn is_finished(&self) -> bool {
        PollThread::is_finished(self)
    }

    fn join(self) -> PollStats {
        PollThread::join(self)
    }
}

/// What the control thread last heard of one game's poll API (module doc, Seen).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PollSeen {
    /// The arrival of its last answer, while it answers.
    pub(crate) answered: Option<Timestamp>,
    /// Why it failed, until it answers.
    pub(crate) failure: Option<String>,
}

/// The poll threads and trackers on the control thread.
pub(crate) struct Polls<W = PollThread> {
    running: Vec<W>,
    /// Asked to stop, not joined yet; a round in flight may still run (module doc, Stop).
    ending: Vec<W>,
    /// What each game's code said of the last round, without the events, while its API answers.
    said: BTreeMap<GameId, Said>,
    seen: BTreeMap<GameId, PollSeen>,
}

impl<W> Default for Polls<W> {
    fn default() -> Self {
        Self {
            running: Vec::new(),
            ending: Vec::new(),
            said: BTreeMap::new(),
            seen: BTreeMap::new(),
        }
    }
}

impl<W: PollWorker> Polls<W> {
    /// Runs exactly the threads of the poll games among `wanted`: stops the others without
    /// waiting for them and starts the missing ones with `start`, except while the game's stopped
    /// thread has not ended (module doc, One thread per game); `fail` takes what failed and why,
    /// for `CommandFailed`.
    pub(crate) fn follow(
        &mut self,
        wanted: &[&'static Game],
        mut start: impl FnMut(&'static Game, &'static PollDef) -> Result<W, PollError>,
        mut fail: impl FnMut(&str, String),
    ) {
        self.reap();
        let wanted: Vec<(&'static Game, &'static PollDef)> =
            wanted.iter().filter_map(|game| game.poll.as_ref().map(|def| (*game, def))).collect();
        let wants = |id: &GameId| wanted.iter().any(|(game, _)| game.id == id.as_str());
        self.seen.retain(|id, _| wants(id));
        let (keep, gone): (Vec<_>, Vec<_>) =
            self.running.drain(..).partition(|thread| wants(thread.game()));
        self.running = keep;
        for mut thread in gone {
            thread.stop();
            self.ending.push(thread);
        }
        for (game, def) in wanted {
            let id = game.game_id();
            let of_game = |thread: &W| *thread.game() == id;
            if self.running.iter().any(of_game) || self.ending.iter().any(of_game) {
                continue;
            }
            self.said.remove(&id);
            match start(game, def) {
                Ok(thread) => {
                    tracing::info!("{}: polling the game's API", label(&id));
                    self.running.push(thread);
                    self.seen.insert(id, PollSeen::default());
                }
                Err(error) => {
                    let reason = error.to_string();
                    fail(&label(&id), reason.clone());
                    self.seen.insert(id, PollSeen { answered: None, failure: Some(reason) });
                }
            }
        }
    }

    /// Joins the stopped threads that ended, each logged (module doc, Statistics); `true` when
    /// one did, so the caller follows again for a start that waited for it.
    pub(crate) fn reap(&mut self) -> bool {
        let ended: Vec<W> = self.ending.extract_if(.., |thread| thread.is_finished()).collect();
        let reaped = !ended.is_empty();
        ended.into_iter().for_each(join_logged);
        reaped
    }

    /// Takes one update of a poll thread, received at `at` (module doc, Updates): the events of
    /// a snapshot go to `out`, a failure to `fail`.
    pub(crate) fn take(
        &mut self,
        update: &PollUpdate,
        at: Timestamp,
        out: impl FnMut(Event),
        mut fail: impl FnMut(&str, String),
    ) {
        let game = update.game();
        let seen = self.seen.entry(game.clone()).or_default();
        match update {
            PollUpdate::Answering(_) => {
                tracing::info!("{}: the game's API answers", label(game));
                *seen = PollSeen { answered: Some(at), failure: None };
            }
            PollUpdate::Silent(_) => {
                tracing::info!("{}: the game's API stopped answering", label(game));
                seen.answered = None;
                self.said.remove(game);
            }
            PollUpdate::Failed(_, reason) => {
                seen.failure = Some(reason.clone());
                fail(&label(game), reason.clone());
            }
            PollUpdate::Said(_, said, _) => {
                *seen = PollSeen { answered: Some(at), failure: None };
                let kinds = bsp_games::by_id(game).map_or(&[][..], |game| game.events);
                said.events.iter().filter_map(|event| event.received(kinds)).for_each(out);
                self.said.insert(game.clone(), Said { events: Vec::new(), ..said.clone() });
            }
        }
    }

    /// The fact of `kind` that `game`'s code states of the match its last round showed
    /// (`bsp_integration::PollTracker::facet`), for the clips' facets (`crate::clips::facets`).
    pub(crate) fn facet(&self, game: &GameId, kind: FacetKind) -> Option<&str> {
        self.said.get(game)?.facet(kind)
    }

    /// What was last heard of `game`'s API while it is wanted (module doc, Seen).
    pub(crate) fn seen(&self, game: &GameId) -> Option<&PollSeen> {
        self.seen.get(game)
    }

    /// Stops every thread and waits until each ended (at shutdown only, module doc, Stop).
    pub(crate) fn stop(&mut self) {
        for thread in &mut self.running {
            thread.stop();
        }
        self.ending.append(&mut self.running);
        self.ending.drain(..).for_each(join_logged);
    }
}

fn join_logged<W: PollWorker>(thread: W) {
    let name = label(thread.game());
    let PollStats { rounds, answered, unanswered, failed } = thread.join();
    tracing::info!(
        "{name}: polling stopped after {rounds} rounds, {answered} answered, {unanswered} not \
         answered, {failed} failed"
    );
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use bsp_integration::SaidEvent;
    use bsp_model::time::TimeSpan;

    use super::*;

    fn league_id() -> GameId {
        GameId::new("league-of-legends")
    }

    fn league() -> &'static Game {
        bsp_games::by_id(&league_id()).expect("a registered game")
    }

    fn profile(id: &str) -> GameProfile {
        bsp_games::catalog().by_id(&GameId::new(id)).expect("a catalog game").clone()
    }

    const NO_GAME: [&str; 0] = [];

    fn ids(games: &[&'static Game]) -> Vec<&'static str> {
        games.iter().map(|game| game.id).collect()
    }

    #[test]
    fn a_league_session_wants_its_api_until_the_owner_switches_the_game_off() {
        let on = AutoClipSettings::default();
        assert_eq!(ids(&wanted(Some(&profile("league-of-legends")), &on)), ["league-of-legends"]);
        assert_eq!(ids(&wanted(Some(&profile("cs2")), &on)), NO_GAME, "a push game polls nothing");
        let mut off = on;
        off.disabled_games = vec![league_id()];
        assert_eq!(ids(&wanted(Some(&profile("league-of-legends")), &off)), NO_GAME);
    }

    #[test]
    fn a_thread_that_cannot_start_is_reported_under_its_label_and_tried_again() {
        let mut polls = Polls::<PollThread>::default();
        let mut started = Vec::new();
        let mut failures = Vec::new();
        for _ in 0..2 {
            let start = |game: &'static Game, _| {
                started.push(game.game_id());
                Err(PollError::Thread(io::Error::other("no threads left")))
            };
            polls.follow(&[league()], start, |what, reason| {
                failures.push((what.to_owned(), reason));
            });
        }
        assert_eq!(started, [league_id(), league_id()], "tried at each change");
        let reason = "cannot start the poll thread: no threads left".to_owned();
        let label = label(&league_id());
        assert_eq!(failures, [(label.clone(), reason.clone()), (label, reason)]);
    }

    /// A poll thread whose round stays in flight until the test ends it. Joining it before
    /// fails the test, where a real join would hold the control thread.
    struct InFlight {
        game: GameId,
        stopped: bool,
        round_ended: Arc<AtomicBool>,
    }

    impl InFlight {
        fn new(round_ended: &Arc<AtomicBool>) -> Self {
            Self { game: league_id(), stopped: false, round_ended: Arc::clone(round_ended) }
        }
    }

    impl PollWorker for InFlight {
        fn game(&self) -> &GameId {
            &self.game
        }

        fn stop(&mut self) {
            self.stopped = true;
        }

        fn is_finished(&self) -> bool {
            self.stopped && self.round_ended.load(Ordering::Relaxed)
        }

        fn join(self) -> PollStats {
            assert!(self.is_finished(), "joined while its round was in flight");
            PollStats { rounds: 1, answered: 1, unanswered: 0, failed: 0 }
        }
    }

    #[test]
    fn a_switch_off_returns_while_a_round_is_in_flight_and_the_game_restarts_once_it_ended() {
        // A follow that waited for the round in a loop would never return.
        let mut polls = Polls::default();
        let no_failure = |what: &str, reason: String| panic!("{what} failed: {reason}");
        let first = Arc::new(AtomicBool::new(false));
        polls.follow(&[league()], |_, _| Ok(InFlight::new(&first)), no_failure);

        // The user switches League's auto clips off mid-match, a round in flight.
        polls.follow(&[], |_, _| unreachable!("nothing is wanted"), no_failure);
        assert_eq!((polls.running.len(), polls.ending.len()), (0, 1), "set aside, not joined");
        assert!(polls.ending.iter().all(|thread| thread.stopped), "and asked to stop");
        // And on again before the round ended: no second thread beside the first.
        let beside =
            |_, _| -> Result<InFlight, PollError> { panic!("a second thread of the game") };
        polls.follow(&[league()], beside, no_failure);
        assert!(!polls.reap(), "nothing ended yet");

        first.store(true, Ordering::Relaxed);
        assert!(polls.reap(), "the ended thread is joined");
        assert!(polls.ending.is_empty());
        let second = Arc::new(AtomicBool::new(true));
        let mut started = 0;
        let start = |_, _| {
            started += 1;
            Ok(InFlight::new(&second))
        };
        polls.follow(&[league()], start, no_failure);
        assert_eq!((started, polls.running.len()), (1, 1), "the follow after the reap starts it");
        polls.stop();
        assert!(polls.running.is_empty() && polls.ending.is_empty(), "shutdown joins every thread");
    }

    #[test]
    fn what_was_seen_of_a_game_follows_its_answers_and_failures_while_it_is_wanted() {
        let game = league_id();
        let at = Timestamp::from_hns;
        let mut polls = Polls::default();
        let no_events = |event: Event| panic!("no snapshot was taken: {event:?}");
        let cannot = |_, _| Err(PollError::Thread(io::Error::other("no threads left")));
        polls.follow(&[league()], cannot, |_, _| {});
        let failure = Some("cannot start the poll thread: no threads left".to_owned());
        assert_eq!(polls.seen(&game), Some(&PollSeen { answered: None, failure }));

        let round_ended = Arc::new(AtomicBool::new(true));
        polls.follow(&[league()], |_, _| Ok(InFlight::new(&round_ended)), |_, _| {});
        assert_eq!(polls.seen(&game), Some(&PollSeen::default()), "a start begins afresh");
        polls.take(&PollUpdate::Answering(game.clone()), at(5), no_events, |_, _| {});
        assert_eq!(polls.seen(&game).and_then(|s| s.answered), Some(at(5)));
        let failed = PollUpdate::Failed(game.clone(), "a malformed response".to_owned());
        polls.take(&failed, at(6), no_events, |_, _| {});
        let seen = polls.seen(&game).cloned().unwrap_or_default();
        assert_eq!(seen.failure.as_deref(), Some("a malformed response"));
        polls.take(&PollUpdate::Answering(game.clone()), at(7), no_events, |_, _| {});
        assert_eq!(polls.seen(&game), Some(&PollSeen { answered: Some(at(7)), failure: None }));
        polls.take(&PollUpdate::Silent(game.clone()), at(8), no_events, |_, _| {});
        assert_eq!(polls.seen(&game), Some(&PollSeen::default()), "silent: no answer, no failure");

        polls.follow(&[], |_, _| unreachable!("nothing is wanted"), |_, _| {});
        assert_eq!(polls.seen(&game), None, "no longer wanted");
        polls.stop();
    }

    /// What a round said counts for its own game only, and a silence forgets it. That the next
    /// round is a baseline is the code's part (`bsp_integration`, `GameAsk::Silent`).
    #[test]
    fn a_snapshot_feeds_its_own_games_tracker_and_a_reset_starts_over() {
        let mut polls = Polls::<PollThread>::default();
        let (first, second) = (league_id(), GameId::new("cs2"));
        let time = Timestamp::from_hns(1);
        let kill = SaidEvent { kind: "kill".into(), value: 0, lead: TimeSpan::ZERO, time };
        let take = |polls: &mut Polls<_>, update: &PollUpdate| {
            let mut kills = 0;
            polls.take(update, time, |_| kills += 1, |what, why| panic!("{what}: {why}"));
            kills
        };
        let said = |game: &GameId, kills: usize| {
            let facets = vec![(FacetKind::Mode, "ranked".to_owned())];
            let said = Said { events: vec![kill.clone(); kills], facets, ..Said::default() };
            PollUpdate::Said(game.clone(), said, time)
        };
        assert_eq!(take(&mut polls, &said(&first, 2)), 2);
        assert_eq!(polls.facet(&first, FacetKind::Mode), Some("ranked"));
        assert_eq!(polls.facet(&second, FacetKind::Mode), None, "the other game said nothing");
        assert_eq!(take(&mut polls, &said(&second, 1)), 1);
        assert_eq!(take(&mut polls, &PollUpdate::Silent(first.clone())), 0);
        assert_eq!(polls.facet(&first, FacetKind::Mode), None, "the silence forgot it");
        assert_eq!(polls.facet(&second, FacetKind::Mode), Some("ranked"));
    }
}
