//! The games' stats-files sources (`GameSource::StatsFiles`) on the control thread: one
//! `bsp_events::stats_files::StatsThread` per running game that reads stats files (a
//! game's highscore belongs to its own run, whichever game holds the capture).
//!
//! - **When.** While a run of the game exists and the game has the source and is not in
//!   `auto_clips.disabled_games` ([`runs_for`]). The control thread follows after every change of
//!   the runs, the catalog or the settings ([`StatsWatch::follow`]). No code keys on a game's id:
//!   the folder and the reader come from the game's integration (`bsp_integration::StatsDef`,
//!   [`wanted`]).
//! - **The folder** is looked up when the thread starts, below the root the game's integration
//!   names (`bsp_events::stats_files::find_stats`): a Steam library, or the player's folder under
//!   `AppData\LocalLow`. A game whose folder is not found, or whose thread cannot start, is a
//!   `CommandFailed` under the source's label once, and is tried again every [`RETRY_EVERY`]
//!   (our own number) while it is wanted, so a folder the game makes later is found within the
//!   session.
//! - **Stop.** A thread no longer wanted is joined at once: its scan stops between two file reads
//!   (`bsp_events::stats_files`), so the switch holds the control thread for one read at most. Its
//!   counters go to the log under the label. Each game's watch starts, fails, waits and stops on
//!   its own.
//! - **Updates** ([`StatsWatch::take`]). A highscore becomes an event of the kind its game names
//!   for one (`StatsDef::highscore`) with its run as the event's lead, at the run's end:
//!   the file's last write on the wall clock, mapped to the engine's clock
//!   by the arrival's two clocks ([`Arrival::time_of`]); and its title becomes the caption of the
//!   clips that hold it (`crate::clips::window`, Titles). A run that is no highscore is a log
//!   line with the best it did not beat, so a run without a clip is explained in the log. Every
//!   run, a highscore or not, also tells from when to when it was played and the facts its file
//!   states of it, for the clips that show it (`crate::clips::facets`, Stretches). A
//!   failure is a `CommandFailed` under the label, as a poll source's failures are; no health
//!   issue. A history that did not answer for a run (`StatsUpdate::HistoryUnread`) is a warning
//!   in the log under the label and changes no state: the watch reads on, and the run that
//!   follows was judged by the folder alone.
//! - **Seen** ([`StatsWatch::seen`], for `control::sources::integrations`): each game's watch since its
//!   folder read, cleared when it fails, and its failure until it reads again.

use bsp_events::stats_files::{Highscore, Run, StatsCounts, StatsThread, StatsUpdate};
use bsp_integration::{Game, StatsDef};
use bsp_model::clip::Facet;
use bsp_model::event::{Event, EventDef, EventSource};
use bsp_model::game::{GameId, GameProfile, GameSource};
use bsp_model::settings::AutoClipSettings;
use bsp_model::time::{TimeSpan, Timestamp, WallTime};

/// How long a game whose watch did not start waits for the next try (module doc, The folder).
pub(crate) const RETRY_EVERY: TimeSpan = TimeSpan::from_secs(30);

/// Whether `game`'s stats-files source runs (module doc, When).
pub(crate) fn runs_for(game: &GameProfile, auto_clips: &AutoClipSettings) -> bool {
    game.has_source(GameSource::StatsFiles) && !auto_clips.disabled_games.contains(&game.id)
}

/// The game whose stats folder is watched for a run of `game`: its own integration, when it
/// reads stats files and the source runs.
pub(crate) fn wanted(
    game: Option<&GameProfile>,
    auto_clips: &AutoClipSettings,
) -> Option<&'static Game> {
    let game = game.filter(|game| runs_for(game, auto_clips))?;
    bsp_games::by_id(&game.id).filter(|integration| integration.stats.is_some())
}

/// "KovaaK's integration": what a stats game's failures and log lines are reported under.
pub(crate) fn label(game: &GameId) -> String {
    let name = bsp_games::by_id(game).map_or(game.as_str(), |integration| integration.name);
    GameSource::StatsFiles.label(name)
}

/// When an update reached the sink, on the engine's clock and on the wall clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Arrival {
    pub(crate) at: Timestamp,
    pub(crate) wall: WallTime,
}

impl Arrival {
    /// The engine's time of the wall time `wall`, at or before the arrival.
    pub(crate) fn time_of(self, wall: WallTime) -> Timestamp {
        let ago = self.wall.as_unix_millis().saturating_sub(wall.as_unix_millis());
        self.at - TimeSpan::from_millis(ago.max(0))
    }
}

/// What [`StatsWatch`] needs of a stats thread: [`StatsThread`] in the recorder.
pub(crate) trait StatsWorker {
    /// The game whose folder it watches.
    fn game(&self) -> &GameId;
    /// Stops it and waits until it ended (module doc, Stop); its counters.
    fn join(self) -> StatsCounts;
}

impl StatsWorker for StatsThread {
    fn game(&self) -> &GameId {
        StatsThread::game(self)
    }

    fn join(self) -> StatsCounts {
        StatsThread::join(self)
    }
}

/// What the control thread last heard of the watched game (module doc, Seen).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StatsSeen {
    /// Since when its folder reads, while it does.
    pub(crate) watching: Option<Timestamp>,
    /// Why its watch failed, until it reads again.
    pub(crate) failure: Option<String>,
}

/// One wanted game's watch (module doc): the kind a highscore of it is
/// (`StatsDef::highscore`), its thread while it runs, what was heard of it, and when a watch
/// that did not start is tried again.
struct Watch<W> {
    game: GameId,
    highscore: &'static EventDef,
    running: Option<W>,
    seen: StatsSeen,
    retry: Option<Timestamp>,
}

/// The stats threads of the runs' games on the control thread.
pub(crate) struct StatsWatch<W = StatsThread> {
    watches: Vec<Watch<W>>,
}

impl<W> Default for StatsWatch<W> {
    fn default() -> Self {
        Self { watches: Vec::new() }
    }
}

impl<W: StatsWorker> StatsWatch<W> {
    /// Runs exactly the threads of the games `wanted` at `now`: joins the threads of games no
    /// longer wanted and starts each wanted one with `start`, which looks up its folder (module
    /// doc, The folder); `fail` takes what failed and why, for `CommandFailed`.
    pub(crate) fn follow(
        &mut self,
        wanted: &[&'static Game],
        now: Timestamp,
        mut start: impl FnMut(&'static Game, &'static StatsDef) -> Result<W, String>,
        mut fail: impl FnMut(&str, String),
    ) {
        let source = |game: &&'static Game| {
            let def = game.stats.as_ref()?;
            Some((*game, def, game.event(def.highscore)?))
        };
        let wanted: Vec<_> = wanted.iter().filter_map(source).collect();
        let wants = |id: &GameId| wanted.iter().any(|(game, ..)| game.game_id() == *id);
        let (kept, gone): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.watches).into_iter().partition(|watch| wants(&watch.game));
        self.watches = kept;
        for watch in gone {
            if let Some(thread) = watch.running {
                stop_logged(thread);
            }
        }
        for (game, def, highscore) in wanted {
            let id = game.game_id();
            let known = self.watches.iter().position(|watch| watch.game == id);
            let at = if let Some(at) = known {
                at
            } else {
                self.watches.push(Watch {
                    game: id.clone(),
                    highscore,
                    running: None,
                    seen: StatsSeen::default(),
                    retry: None,
                });
                self.watches.len() - 1
            };
            let watch = &mut self.watches[at];
            if watch.running.is_some() || watch.retry.is_some_and(|retry| now < retry) {
                continue;
            }
            match start(game, def) {
                Ok(thread) => {
                    tracing::info!("{}: watching the game's stats folder", label(&id));
                    watch.running = Some(thread);
                    watch.seen = StatsSeen::default();
                    watch.retry = None;
                }
                Err(reason) => {
                    if watch.seen.failure.as_ref() != Some(&reason) {
                        fail(&label(&id), reason.clone());
                    }
                    watch.seen = StatsSeen { watching: None, failure: Some(reason) };
                    watch.retry = Some(now + RETRY_EVERY);
                }
            }
        }
    }

    /// Whether a watch that did not start is due to be tried again at `now`.
    pub(crate) fn retry_due(&self, now: Timestamp) -> bool {
        self.watches.iter().any(|watch| watch.retry.is_some_and(|at| now >= at))
    }

    /// Takes one update of the stats thread, received at `arrival` (module doc, Updates): a
    /// run's start, end and facets go to `played`, a highscore's event and title to `out`, a
    /// failure to `fail`, a run that is no highscore to the log.
    pub(crate) fn take(
        &mut self,
        update: StatsUpdate,
        arrival: Arrival,
        played: impl FnOnce((Timestamp, Timestamp), Vec<Facet>),
        out: impl FnOnce(Event, String),
        fail: impl FnOnce(&str, String),
    ) {
        let game = update.game().clone();
        let Some(watch) = self.watches.iter_mut().find(|watch| watch.game == game) else {
            return;
        };
        let (kind, seen) = (watch.highscore, &mut watch.seen);
        match update {
            StatsUpdate::Watching(_) => {
                tracing::info!("{}: the game's stats folder reads", label(&game));
                *seen = StatsSeen { watching: Some(arrival.at), failure: None };
            }
            StatsUpdate::Failed(_, reason) => {
                *seen = StatsSeen { watching: None, failure: Some(reason.clone()) };
                fail(&label(&game), reason);
            }
            StatsUpdate::HistoryUnread(_, reason) => {
                let name = label(&game);
                tracing::warn!(
                    "{name}: the game's run history did not read, so the next run is judged by \
                     the stats folder alone: {reason}"
                );
            }
            StatsUpdate::Highscore(_, highscore) => {
                let Highscore { run, title, ended, facets } = highscore;
                let time = arrival.time_of(ended);
                played((time - run, time), facets);
                out(Event::new(kind, time, EventSource::GameApi).after(run), title);
            }
            StatsUpdate::Run(_, run) => {
                let Run { title, best, length, ended, facets } = run;
                let name = label(&game);
                tracing::info!(
                    "{name}: {title} is no highscore; the best earlier run scored {best}"
                );
                let end = arrival.time_of(ended);
                played((end - length, end), facets);
            }
        }
    }

    /// What was last heard of `game`'s folder while it is wanted (module doc, Seen).
    pub(crate) fn seen(&self, game: &GameId) -> Option<&StatsSeen> {
        self.watches.iter().find(|watch| watch.game == *game).map(|watch| &watch.seen)
    }

    /// Stops every thread and waits for each, logged (module doc, Stop); the wanted games stay.
    pub(crate) fn stop(&mut self) {
        for watch in &mut self.watches {
            if let Some(thread) = watch.running.take() {
                stop_logged(thread);
            }
        }
    }
}

/// Stops `thread` and waits for it, logged (module doc, Stop).
fn stop_logged<W: StatsWorker>(thread: W) {
    let name = label(thread.game());
    let StatsCounts { wakes, listings, runs, highscores, failures } = thread.join();
    tracing::info!(
        "{name}: stopped watching after {wakes} wakes, {listings} listings, {runs} runs, \
         {highscores} highscores, {failures} failures"
    );
}

#[cfg(test)]
#[path = "stats_files_tests.rs"]
mod tests;
