//! The integration status (`bsp_model::game` module `integration`) on the control thread: what
//! each source of each game does now, gathered when the status is published and sent to the
//! recorder as `PipelineEvent::IntegrationsChanged` when it changed.
//!
//! - **Sources.** Every catalog game with sources, in the catalog's order, each source in the
//!   game's order. Nothing keys on a game's id (DT-01): the sources come from the catalog. The
//!   status lists no event kinds: a game declares them (`bsp_integration::Game::events`).
//! - **States**, in the model's order (off, a problem, not running, receiving, waiting), from:
//!   - push: on while the game's push integration is installed and the game is not switched off;
//!     the taken port or `Gsi::problem`; receiving while its last payload is at most [`PUSH_FRESH`] old, and mode
//!     off then while its match runs in a mode the user keeps off (`Gsi::mode_off`);
//!   - poll: on while `poll::runs_for`; while a run of the game exists, `Polls::seen`: its
//!     failure, and receiving while its last answer is at most [`POLL_FRESH`] old;
//!   - stats files: on while `stats_files::runs_for`; while a run of the game exists,
//!     `StatsWatch::seen`: its failure (a folder not found among them), and receiving while its
//!     folder reads, waiting before;
//!   - a log: on while `log_tail::runs_for`; while a run of the game exists, `LogWatch::seen`:
//!     its failure, and receiving while its file reads, waiting before (the game has not made
//!     it yet); mode off while the run's match facts name a mode the user keeps off
//!     (`crate::control::run::facts`);
//!   - a match report: on while `report::runs_for`; while a run of the game exists, waiting
//!     from the game's start and through every match and fetch, then until the next match
//!     starts receiving after a report that read, or the reason a match has none
//!     (`super::report`, No report);
//!   - screen rules: on while `detect::runs_for` (off while the game's match report runs); the load
//!     failure of the profile in the user's HUD language (`IntegrationSettings::language`) at any
//!     time, and while a run of the game exists the detector's own (`Live::detector_look`): why it
//!     did not set up or why it stopped, and receiving while it ticked within [`DETECT_FRESH`]. A
//!     run without a pipeline (replay buffer off, no recording, or another game holds the capture)
//!     runs no detector: waiting.
//! - **Bounds, our own.** A push game posts at least every 30 s (the config's heartbeat,
//!   `bsp_events::gsi_config`), so 35 s; a poll API answers once a second and a detector passes up
//!   to ten times a second while frames come, so 5 s each.
//! - **Profiles.** Whether a screen-rules game's shipped profile loads is checked once per game
//!   and HUD language and kept with its load error, until the games change ([`forget_profiles`]).
//! - **Last event** ([`saw`]): per game and source, the wall time of the latest event the source
//!   gave the game's run in this recorder run, from the event's own QPC time.
//! - **Sending** ([`publish`], at the end of every status publish, so at least once a second):
//!   nothing before the first settings; then the list when it differs from the one sent last and
//!   at least [`NOTICE_GAP`] (our own) after it; a change inside the gap goes out with the next
//!   publish after the gap. A payload, a poll answer or a detector pass never sends by itself.

use std::collections::BTreeMap;

use bsp_detect::profile::{Profile, ProfileError};
use bsp_i18n::t;
use bsp_integration::Game;
use bsp_model::control::PipelineEvent;
use bsp_model::game::{
    GameId, GameIntegration, GameProfile, GameSource, ModeDef, SourceState, SourceStatus,
    auto_clips_on,
};
use bsp_model::settings::Settings;
use bsp_model::time::{TimeSpan, Timestamp, WallTime};

use crate::gsi::Gsi;
use crate::poll::Polls;
use crate::stats_files::StatsWatch;
use crate::{detect, poll, stats_files};

use super::log_tail::{self, LogWatch};
use super::report;
use crate::control::run::Run;
use crate::control::{Control, Scope};

/// A push source receives while its last payload is at most this old (module doc, Bounds).
pub(in crate::control) const PUSH_FRESH: TimeSpan = TimeSpan::from_secs(35);
/// A poll source receives while its last answer is at most this old.
pub(in crate::control) const POLL_FRESH: TimeSpan = TimeSpan::from_secs(5);
/// Screen rules receive while the detector ticked at most this long ago.
pub(in crate::control) const DETECT_FRESH: TimeSpan = TimeSpan::from_secs(5);
/// The shortest gap between two lists sent (module doc, Sending).
pub(in crate::control) const NOTICE_GAP: TimeSpan = TimeSpan::from_secs(1);

/// Per screen-rules game and HUD language, whether its shipped profile loads, or why not.
type ProfileLoads = BTreeMap<(GameId, Option<String>), Result<(), String>>;

/// What the status remembers between publishes (module doc).
#[derive(Default)]
pub(in crate::control) struct Integrations {
    /// The wall time of each source's last event (module doc, Last event).
    last_events: BTreeMap<(GameId, GameSource), WallTime>,
    profiles: ProfileLoads,
    /// The list sent last and when.
    sent: Option<(Vec<GameIntegration>, Timestamp)>,
}

/// The run of `game` took an event of `source` at `at` (module doc, Last event).
pub(in crate::control) fn saw(
    control: &mut Control,
    game: &GameId,
    source: GameSource,
    at: Timestamp,
) {
    let wall = control.wall_at(at);
    let last = control.integrations.last_events.entry((game.clone(), source)).or_insert(wall);
    *last = (*last).max(wall);
}

/// The games are others now, and so may be their profiles (module doc, Profiles).
pub(in crate::control) fn forget_profiles(control: &mut Control) {
    control.integrations.profiles.clear();
}

/// Sends the list when it changed (module doc, Sending).
pub(in crate::control) fn publish(control: &mut Control, now: Timestamp) {
    let sent = control.integrations.sent.as_ref();
    if sent.is_some_and(|(_, at)| now.since(*at) < NOTICE_GAP) {
        return;
    }
    let Some(list) = gather(control, now) else { return };
    if control.integrations.sent.as_ref().is_some_and(|(sent, _)| *sent == list) {
        return;
    }
    control.integrations.sent = Some((list.clone(), now));
    (control.sink)(PipelineEvent::IntegrationsChanged(list));
}

/// What the gather reads of the control thread's state.
struct Parts<'a> {
    settings: &'a Settings,
    runs: &'a mut [Run],
    gsi: &'a Gsi,
    polls: &'a Polls,
    stats: &'a StatsWatch,
    log: &'a LogWatch,
    profiles: &'a mut ProfileLoads,
    last_events: &'a BTreeMap<(GameId, GameSource), WallTime>,
    scope: &'a Scope,
}

/// The list now; `None` before the first settings.
fn gather(control: &mut Control, now: Timestamp) -> Option<Vec<GameIntegration>> {
    let Control { sent, runs, scope, catalog, gsi, polls, stats, log, integrations, .. } = control;
    let mut parts = Parts {
        settings: sent.as_ref()?,
        runs,
        gsi,
        polls,
        stats,
        log,
        profiles: &mut integrations.profiles,
        last_events: &integrations.last_events,
        scope,
    };
    let mut list = Vec::new();
    for game in catalog.games().iter().filter(|game| !game.sources.is_empty()) {
        let auto_clips = auto_clips_on(game, parts.settings);
        let sources =
            game.sources.iter().map(|&source| status(&mut parts, game, source, now)).collect();
        list.push(GameIntegration { game: game.id.clone(), auto_clips, sources });
    }
    Some(list)
}

/// What the engine saw of one source, for [`state`].
#[derive(Clone, Copy, Debug)]
struct Seen<'a> {
    /// The user's switch lets it run.
    on: bool,
    problem: Option<Problem<'a>>,
    /// A run of its game exists.
    runs: bool,
    /// The arrival of its last data.
    data: Option<Timestamp>,
    /// How old its data may be while it receives.
    fresh: TimeSpan,
    /// While it receives, the mode and the map of a match whose mode makes no auto clips.
    mode_off: Option<(&'static ModeDef, &'a str)>,
}

#[derive(Clone, Copy, Debug)]
enum Problem<'a> {
    PortInUse(u16),
    Reason(&'a str),
}

/// The state of a source (module doc, States).
fn state(seen: Seen<'_>, now: Timestamp) -> SourceState {
    if !seen.on {
        return SourceState::Off;
    }
    match seen.problem {
        Some(Problem::PortInUse(port)) => return SourceState::PortInUse { port },
        Some(Problem::Reason(reason)) => return SourceState::Problem { reason: reason.to_owned() },
        None => {}
    }
    if !seen.runs {
        return SourceState::NotRunning;
    }
    let fresh = seen.data.is_some_and(|at| now.since(at) <= seen.fresh);
    match seen.mode_off {
        _ if !fresh => SourceState::Waiting,
        Some((mode, map)) => {
            SourceState::ModeOff { mode: mode.key.to_owned(), map: map.to_owned() }
        }
        None => SourceState::Receiving,
    }
}

/// One source of `game` now (module doc, States).
fn status(
    parts: &mut Parts<'_>,
    game: &GameProfile,
    source: GameSource,
    now: Timestamp,
) -> SourceStatus {
    let runs = parts.runs.iter().any(|run| *run.game() == game.id);
    let auto_clips = &parts.settings.auto_clips;
    let state = match source {
        GameSource::LocalApiPush => {
            let installed = parts.settings.integrations.installed.contains(&game.id);
            let gsi = parts.gsi;
            let problem = gsi.port_in_use().map(Problem::PortInUse);
            let seen = Seen {
                on: installed && !auto_clips.disabled_games.contains(&game.id),
                problem: problem.or_else(|| gsi.problem(&game.id).map(Problem::Reason)),
                runs,
                data: gsi.last_payload(&game.id),
                fresh: PUSH_FRESH,
                mode_off: gsi.mode_off(&game.id, &parts.settings.integrations),
            };
            state(seen, now)
        }
        GameSource::LocalApiPoll => {
            let heard = parts.polls.seen(&game.id).filter(|_| runs);
            let seen = Seen {
                on: poll::runs_for(game, auto_clips),
                problem: heard.and_then(|h| h.failure.as_deref()).map(Problem::Reason),
                runs,
                data: heard.and_then(|h| h.answered),
                fresh: POLL_FRESH,
                mode_off: None,
            };
            state(seen, now)
        }
        GameSource::StatsFiles => {
            let heard = parts.stats.seen(&game.id).filter(|_| runs);
            let seen = Seen {
                on: stats_files::runs_for(game, auto_clips),
                problem: heard.and_then(|h| h.failure.as_deref()).map(Problem::Reason),
                runs,
                // A folder that reads is live now: there is no data to grow old.
                data: heard.and_then(|h| h.watching).map(|_| now),
                fresh: TimeSpan::ZERO,
                mode_off: None,
            };
            state(seen, now)
        }
        GameSource::LogFile => state(log_seen(parts, game, runs, now), now),
        GameSource::MatchReport => {
            let run = parts.runs.iter().find(|run| *run.game() == game.id);
            let outcome = run.and_then(|run| run.report.outcome());
            let failed = outcome.and_then(|outcome| outcome.as_ref().err());
            let seen = Seen {
                on: report::runs_for(game, parts.scope.integration(&game.id), parts.settings),
                problem: failed.map(|reason| Problem::Reason(reason)),
                runs,
                // A report that read stays the source's state until the next match starts.
                data: outcome.filter(|outcome| outcome.is_ok()).map(|_| now),
                fresh: TimeSpan::ZERO,
                mode_off: None,
            };
            state(seen, now)
        }
        GameSource::ScreenRules => {
            let hud = parts.scope.integration(&game.id);
            let language = hud.and_then(|hud| parts.settings.integrations.language(&hud.game_id()));
            let key = (game.id.clone(), language.map(str::to_owned));
            let profile =
                parts.profiles.entry(key).or_insert_with(|| profile_loads(game, hud, language));
            let run = parts.runs.iter_mut().find(|run| *run.game() == game.id);
            let live = run.and_then(|run| run.live.as_mut());
            let (problem, data) = match (&*profile, live.and_then(|live| live.detector_look(now))) {
                (Err(reason), _) => (Some(Problem::Reason(reason.as_str())), None),
                (Ok(()), Some(Err(reason))) => (Some(Problem::Reason(reason)), None),
                (Ok(()), Some(Ok(ticked))) => (None, ticked),
                (Ok(()), None) => (None, None),
            };
            let on = detect::runs_for(game, hud, parts.settings);
            let seen = Seen { on, problem, runs, data, fresh: DETECT_FRESH, mode_off: None };
            state(seen, now)
        }
    };
    let last_event = parts.last_events.get(&(game.id.clone(), source)).copied();
    SourceStatus { source, state, last_event }
}

/// What was seen of `game`'s log source at `now` (module doc, States); `runs` whether a run of
/// it exists.
fn log_seen<'a>(parts: &'a Parts<'_>, game: &GameProfile, runs: bool, now: Timestamp) -> Seen<'a> {
    let heard = parts.log.seen(&game.id).filter(|_| runs);
    let run = parts.runs.iter().find(|run| *run.game() == game.id);
    let mode_off = run.and_then(|run| {
        let choices = &run.settings.integrations;
        let mode = run.facts.mode().filter(|mode| !choices.auto_clips_in(&game.id, mode))?;
        Some((mode, run.facts.map.as_deref().unwrap_or_default()))
    });
    Seen {
        on: log_tail::runs_for(game, &parts.settings.auto_clips),
        problem: heard.and_then(|h| h.failure.as_deref()).map(Problem::Reason),
        runs,
        // A file that reads is live now: a log line may be minutes away in the menus.
        data: heard.and_then(|h| h.reading).map(|_| now),
        fresh: TimeSpan::ZERO,
        mode_off,
    }
}

/// Whether `game`'s shipped profile loads, from the game `hud` whose HUD it reads
/// (`crate::control::Scope::integration`) in the HUD language `language`, or why it did not.
fn profile_loads(
    game: &GameProfile,
    hud: Option<&Game>,
    language: Option<&str>,
) -> Result<(), String> {
    hud.ok_or_else(|| ProfileError::NoHud(game.name.clone()))
        .and_then(|hud| Profile::for_game(hud, language))
        .map(|_| ())
        .map_err(|error| t!("detector.profile", error = error.to_string()))
}

#[cfg(test)]
#[path = "integrations_tests.rs"]
mod tests;
