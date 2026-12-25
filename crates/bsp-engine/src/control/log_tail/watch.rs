//! The tail threads of the runs' games and what was heard of each (module doc of `log_tail`,
//! When and Seen).

use bsp_events::log_tail::{LogCounts, LogTailThread};
use bsp_integration::{Game, LogDef};
use bsp_model::game::GameId;
use bsp_model::time::Timestamp;

use super::{RETRY_EVERY, label};

/// What [`LogWatch`] needs of a tail thread: [`LogTailThread`] in the recorder, in a test one
/// that starts none.
pub(in crate::control) trait LogWorker {
    /// The game whose log it reads.
    fn game(&self) -> &GameId;
    /// Stops it and waits until it ended; its counters.
    fn join(self: Box<Self>) -> LogCounts;
}

impl LogWorker for LogTailThread {
    fn game(&self) -> &GameId {
        LogTailThread::game(self)
    }

    fn join(self: Box<Self>) -> LogCounts {
        LogTailThread::join(*self)
    }
}

/// What the control thread last heard of a game's log (module doc of `log_tail`, Seen).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::control) struct LogSeen {
    /// Since when its file reads, while it does.
    pub(in crate::control) reading: Option<Timestamp>,
    /// Why its tail failed, until it reads again.
    pub(in crate::control) failure: Option<String>,
}

/// One wanted game's tail: its thread while it runs, what was heard of it, and when a tail that
/// did not start is tried again.
struct Tail {
    game: GameId,
    running: Option<Box<dyn LogWorker>>,
    seen: LogSeen,
    retry: Option<Timestamp>,
}

/// The tail threads of the runs' games on the control thread.
#[derive(Default)]
pub(in crate::control) struct LogWatch {
    tails: Vec<Tail>,
}

impl LogWatch {
    /// Runs exactly the threads of the games `wanted` at `now`: joins the threads of games no
    /// longer wanted and starts each wanted one with `start`; `fail` takes what failed and why,
    /// for `CommandFailed`. Returns the games whose tail it stopped.
    pub(in crate::control) fn follow(
        &mut self,
        wanted: &[&'static Game],
        now: Timestamp,
        mut start: impl FnMut(&'static Game, &'static LogDef) -> Result<Box<dyn LogWorker>, String>,
        mut fail: impl FnMut(&str, String),
    ) -> Vec<GameId> {
        let wanted: Vec<(&'static Game, &'static LogDef)> =
            wanted.iter().filter_map(|game| game.log.as_ref().map(|def| (*game, def))).collect();
        let wants = |id: &GameId| wanted.iter().any(|(game, _)| game.game_id() == *id);
        let (kept, gone): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.tails).into_iter().partition(|tail| wants(&tail.game));
        self.tails = kept;
        let mut stopped = Vec::new();
        for tail in gone {
            if let Some(thread) = tail.running {
                stop_logged(thread);
            }
            stopped.push(tail.game);
        }
        for (game, def) in wanted {
            let id = game.game_id();
            let at = self.tails.iter().position(|tail| tail.game == id).unwrap_or_else(|| {
                let fresh =
                    Tail { game: id.clone(), running: None, seen: LogSeen::default(), retry: None };
                self.tails.push(fresh);
                self.tails.len() - 1
            });
            let Some(tail) = self.tails.get_mut(at) else { continue };
            if tail.running.is_some() || tail.retry.is_some_and(|retry| now < retry) {
                continue;
            }
            match start(game, def) {
                Ok(thread) => {
                    tracing::info!("{}: reading the game's log", label(&id));
                    (tail.running, tail.seen, tail.retry) =
                        (Some(thread), LogSeen::default(), None);
                }
                Err(reason) => {
                    if tail.seen.failure.as_ref() != Some(&reason) {
                        fail(&label(&id), reason.clone());
                    }
                    tail.seen = LogSeen { reading: None, failure: Some(reason) };
                    tail.retry = Some(now + RETRY_EVERY);
                }
            }
        }
        stopped
    }

    /// Whether a tail that did not start is due to be tried again at `now`.
    pub(in crate::control) fn retry_due(&self, now: Timestamp) -> bool {
        self.tails.iter().any(|tail| tail.retry.is_some_and(|at| now >= at))
    }

    /// Whether `game`'s tail runs, so its updates count (module doc of `log_tail`, Routing).
    pub(in crate::control) fn watches(&self, game: &GameId) -> bool {
        self.tails.iter().any(|tail| tail.game == *game && tail.running.is_some())
    }

    /// `game`'s file reads since `at`.
    pub(in crate::control) fn reading(&mut self, game: &GameId, at: Timestamp) {
        if let Some(tail) = self.tails.iter_mut().find(|tail| tail.game == *game) {
            tail.seen = LogSeen { reading: Some(at), failure: None };
        }
    }

    /// `game`'s file failed to read, for `reason`.
    pub(in crate::control) fn failed(&mut self, game: &GameId, reason: String) {
        if let Some(tail) = self.tails.iter_mut().find(|tail| tail.game == *game) {
            tail.seen = LogSeen { reading: None, failure: Some(reason) };
        }
    }

    /// What was last heard of `game`'s log while it is wanted (module doc of `log_tail`, Seen).
    pub(in crate::control) fn seen(&self, game: &GameId) -> Option<&LogSeen> {
        self.tails.iter().find(|tail| tail.game == *game).map(|tail| &tail.seen)
    }

    /// Stops every thread and waits for each, logged; the wanted games stay.
    pub(in crate::control) fn stop(&mut self) {
        for tail in &mut self.tails {
            if let Some(thread) = tail.running.take() {
                stop_logged(thread);
            }
        }
    }
}

/// Stops `thread` and waits for it, logged.
fn stop_logged(thread: Box<dyn LogWorker>) {
    let name = label(thread.game());
    let LogCounts { looks, bytes, lines, facts, files, failures } = thread.join();
    tracing::info!(
        "{name}: stopped reading the game's log after {looks} looks, {bytes} bytes, {lines} \
         lines, {facts} facts, {files} new files, {failures} failures"
    );
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A tail that starts no thread and reads no file.
    pub(in crate::control) struct Ran(pub(in crate::control) GameId);

    impl LogWorker for Ran {
        fn game(&self) -> &GameId {
            &self.0
        }

        fn join(self: Box<Self>) -> LogCounts {
            LogCounts::default()
        }
    }

    fn at(secs: i64) -> Timestamp {
        Timestamp::from_hns(secs * 10_000_000)
    }

    #[test]
    fn a_tail_starts_for_a_wanted_game_retries_after_a_failure_and_stops_when_not_wanted() {
        let valorant = bsp_games::by_id(&GameId::new("valorant")).expect("a registered log game");
        let mut watch = LogWatch::default();
        let mut failures = Vec::new();
        let refuse = |_: &'static Game, _: &'static LogDef| Err("no folder".to_owned());
        watch.follow(&[valorant], at(0), refuse, |what, why| failures.push((what.to_owned(), why)));
        assert_eq!(failures, [("VALORANT integration".to_owned(), "no folder".to_owned())]);
        assert!(!watch.watches(&valorant.game_id()) && !watch.retry_due(at(29)));
        assert!(watch.retry_due(at(30)));
        let start = |game: &'static Game, _: &'static LogDef| {
            let thread: Box<dyn LogWorker> = Box::new(Ran(game.game_id()));
            Ok(thread)
        };
        watch.follow(&[valorant], at(30), start, |_, _| panic!("no failure"));
        assert!(watch.watches(&valorant.game_id()));
        assert_eq!(watch.seen(&valorant.game_id()), Some(&LogSeen::default()), "not read yet");
        watch.reading(&valorant.game_id(), at(31));
        assert_eq!(watch.seen(&valorant.game_id()).and_then(|seen| seen.reading), Some(at(31)));
        let gone = watch.follow(&[], at(40), start, |_, _| panic!("no failure"));
        assert_eq!(gone, [valorant.game_id()]);
        assert!(!watch.watches(&valorant.game_id()) && watch.seen(&valorant.game_id()).is_none());
    }
}
