//! Clips and events on the control thread, each of the run of its game.
//!
//! - **Clips.** A manual clip (`SaveClip`, the holder's run) and an auto clip (a request of a run's
//!   policy) both become a [`ClipPlan`], a ring snapshot of the plan's window from the run's replay
//!   buffer, running or parked (`live`, Park), and a job for the disk thread; the control thread
//!   waits for nothing. A clip needs the run's replay buffer on and its encoder's first sequence
//!   header. An auto clip that comes due while the run's buffer is off is skipped (logged); one
//!   whose moment the run's ring holds no picture of (the run never held the capture, its stages
//!   parked before their first keyframe, its buffer was released, or the moment lies where its game
//!   was not on screen) is skipped with one info line that names the game, the kind and "not on
//!   screen", never a `CommandFailed`. A manual clip without a length takes the clip length of the
//!   holder's game. A clip that starts before the pipeline's last rate change names its measured
//!   bitrate in the sidecar (`live::changes`, Sidecars). While the run's game records input, the
//!   clip's input is copied out of the input log right after the snapshot and travels with the job
//!   (`crate::clips::input`). The sidecar's game and name, the file name and the game's clips
//!   folder are the run's.
//! - **Stretches** (`bsp_ring`, Stretches). A run's ring holds its game
//!   in stretches, one per hold of the capture, with holes between them. Every clip lies inside one
//!   stretch: the one that holds its anchor, else the first that begins after the anchor inside the
//!   window. The anchor of an auto clip is the start it must hold (`ClipRequest::holds`, a run's),
//!   else its first event; of a manual clip the hotkey's time. So an event in the second between
//!   tabbing back and the resumed stage's first keyframe gets its clip from that keyframe, a
//!   highscore read after the user tabbed away is cut from the parked ring up to where its game
//!   left the capture, and a clip cut short by a switch says so in one log line.
//! - **A manual clip after a switch**. The hotkey
//!   saves the holder's part of the window. When the previous holder (the run parked last) was
//!   parked inside the window, its part is saved too, as a second clip from its own ring, when it
//!   is at least [`SECOND_PART_LEAST`] long: "save the last 30 s" three seconds after tabbing away
//!   from a play still saves the play. A hotkey before the resumed stage's first keyframe saves the
//!   previous holder's part alone. The part is anchored where the previous holder's newest stretch
//!   began, so it is that stretch's. A window that ends before the holder's newest stretch began
//!   and that an older stretch of the holder serves is that stretch's alone: the holder was on
//!   screen then.
//! - **Pending auto clips.** Before a session step that ends a run's ring, its buffer or its game,
//!   and before a parked buffer is released, every pending auto clip of the run is cut at once with
//!   what its ring holds ([`flush_policy`]; `effects`, Pending auto clips first): the session is
//!   still the one they were made in, so a session that was buffering saves them and any other
//!   skips them (logged). A settings change that replaces a run's policy cuts them the same way
//!   first.
//! - **Events** belong to the game their source names, never to the holder by inference: push
//!   events (only while a run of the payload's game exists, the game has the push source and the
//!   user installed it, `push_routes`), poll events (only while a run of the update's game exists
//!   and runs its poll source, `poll::runs_for`), highscores of the stats-files sources (module
//!   `stats`), detector events (the game is in the detector's message; only while a run of it
//!   exists and runs its detector, `detect::runs_for`, so an event still in the channel from a run
//!   that ended or a setting before is dropped) go to that run's recent events (markers of manual
//!   clips), and to its trigger policy or, while the run holds a running recording, to the
//!   recording's markers (A long recording marks instead of clipping). A bookmark (the holder's; it
//!   needs a game) goes to the recent events and the recording, never to the policy, so it makes no
//!   clip. Every payload feeds its tracker either way, so the tracker's baseline stays
//!   current; a poll failure is reported only while its source runs. A routed source event's time
//!   is the source's last event in the integration status (`integrations`).
//! - **A long recording marks instead of clipping**. While the holder's run records, its
//!   events become markers of the recording at their own time and kind, and its policy never sees
//!   them, so they start, join and extend no auto clip and use no cooldown: the recording holds the
//!   moment already. A manual clip still saves, with these events as its markers. A group the
//!   policy held before the recording started is saved as it was planned, with the events before
//!   the start alone: the recording does not hold them. After the stop, events go to the policy
//!   again. Another run's events go to its policy: the recording is the holder's alone. Round
//!   states (Rounds) still reach the policy; they start no clip by themselves. The round states
//!   and each new match's facets also go to the recording's course, which the split of
//!   the recording into clips reads (`crate::recording`).
//! - **A run's game for its policy.** Each run's trigger policy judges events by the rule table of
//!   its game, which it resolves from the auto clip settings and the kinds the game declares
//!   (`bsp_policy`, The game's rule table). [`name_game`] hands it both when the run begins
//!   and with every new policy (new settings), never per event; the kinds come from the game's
//!   integration (`super::Scope::integration`), none for a game without one.
//! - **Rounds.** A routed push payload that reports a round state (`bsp_integration::Said::round`,
//!   CS2's) hands it to the run's policy before its events, so the kill of a new round never joins
//!   the round before (`bsp_policy`, Rounds). A log source states its rounds as facts of
//!   the run (`super::run::facts`, Rounds; [`round_stated`]): each at its own time, and a round
//!   start stated for a time still to come reaches the policy before the first event at or after
//!   that time, or once the clock passes it.
//! - **Match modes.** A routed push payload's round state and events go on only while its match
//!   gate is open (`crate::gsi`, Matches and modes): in a mode the user keeps off, and before the
//!   game's tracker knows a match, they are dropped here, so they are neither stored with the
//!   recent events nor marked in a clip or a recording. Every source's events also pass the run's
//!   own mode gate (`super::run::facts`, The mode gate), which a log source states: the HUD
//!   detector's kills of a VALORANT match in a mode kept off, or in the menus, are dropped the same
//!   way, with one log line per match. Manual clips and bookmarks do not pass the gate.
//! - **Facets.** What a push or a poll tracker states of its match after each payload or update,
//!   what a log source states of the match it follows (`match_stated`), and what a stats file
//!   states of a finished run, goes to the facet log (`crate::clips::facets`), whether a run routes
//!   the source's events or not: the facts are the game's, not the user's choice of auto clips. A
//!   clip takes the facets of its window from the log when it is cut; a running recording of the
//!   game is told each new stretch (module `course`).
//! - **What add-ons know** (`crate::clips::known`): each taken event keeps what was true in its
//!   step; an auto clip carries that of its last event, a manual one what was true at the key.
//! - **The ring serves the window.** The policy makes a group final while the ring still holds its
//!   start (`bsp_policy`, The replay buffer serves the clip); an auto clip whose snapshot
//!   starts later than its window anyway (a ring that started after the group did) is saved with
//!   what the ring holds and logged; one whose snapshot starts after the run's start it must hold
//!   (`ClipRequest::holds`, a highscore's) is not saved and logged.
//! - **The detector and poll switches.** After every settings change each running pipeline's
//!   detector flag follows `detect::runs_for`, so `disabled_games` and the match report's switch
//!   turn it without a restart; the poll threads follow `poll::wanted` of every run's game then and
//!   after every change of the runs ([`follow_polls`]).
//! - **Auto clips per day.** A due auto clip of a game whose count is under its limit is cut as
//!   always. One whose count is used up is cut too and goes to the disk thread with the limit: the
//!   library decides there, so clips the user deleted free the limit and the control thread reads
//!   no disk (`crate::clips::budget`).
//! - **Dates.** An auto clip is dated at its window's end, not at its cut: a match report's clips
//!   are cut after the match (`super::report`), and a live one moves by its post-roll's
//!   poll delay, under a second.
//! - **Disk reports.** A written clip is announced (`ClipSaved`), counted, and an auto clip's bytes
//!   go to its game's auto clips per day; a failed one is reported (`CommandFailed` under "Save
//!   clip"), also one whose file failed its check after the write (`crate::clips::check`), which
//!   names the file it kept. The library's sums of the day, from the start-up scan and from each
//!   scan before a clip over the count, replace the count; a clip the library's limit dropped is
//!   logged. The start-up scan also announces a recording recovered after a crash.
//! - **The clips folder.** Each written clip tells the health whether it had to go to the
//!   fallback folder (`crate::health`, Clips folder): one there raises `ClipsFolderUnavailable`
//!   with both folders, one in the clips folder clears it. A failed save leaves it as it was.
//! - **Log.** One info line per decision, never per frame, so live detection can be checked from
//!   the recorder's log: each routed source event (kind, source by its label, confidence, time),
//!   each auto clip request (its window and how many events it holds), and each final group or
//!   event the policy decided makes no clip (no target hit, more than 4 waiting, the pause between
//!   clips), and each clip the auto clips per day dropped, with what the library holds. The policy
//!   is pure and logs nothing; its counters (`bsp_policy::PolicyStats`) name every such decision,
//!   so [`decide`] reads them around each policy step and logs the difference. Times are QPC
//!   seconds, the clock of the events and the clip windows.

mod course;
mod facts;

use std::sync::mpsc::{SyncSender, TrySendError};

use bsp_events::poll::{PollThread, PollUpdate};
use bsp_i18n::{Text, t, text};
use bsp_integration::{Game, Said};
use bsp_model::clip::ClipKind;
use bsp_model::control::PipelineEvent;
use bsp_model::event::{BOOKMARK, Event, EventSource};
use bsp_model::game::{GameId, GameSource};
use bsp_model::ids::ClipId;
use bsp_model::settings::HotkeyAction;
use bsp_model::stats::HealthIssue;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_policy::{ClipRequest, PolicyStats, TriggerPolicy};
use bsp_store::library::{ClipEntry, FellBack};

use crate::clips::disk::{ClipJob, DiskJob, DiskReport};
use crate::clips::input::ClipInput;
use crate::clips::sidecar::Draft;
use crate::clips::window::{ClipPlan, ClipSource, EventLog, plan_clip};
use crate::clock::SharedClock;
use crate::platform;
use crate::ring::ClipGap;
use crate::stats::StageCounters;
use crate::{detect, poll};

use self::course::{follow_opening, on_round, tell_recording};
pub(super) use self::course::{match_stated, run_played};
pub(super) use self::facts::round_stated;
use self::facts::{admitted, advance_rounds};
use super::live::Live;
use super::run::Run;
use super::session::no_game;
use super::{Control, ControlMessage, integrations, report};

const SAVE_CLIP: Text = HotkeyAction::SaveClip.text();
const BUFFER_OFF: Text = text!("clip.buffer_off");
/// The shortest previous holder's part a manual clip saves (module doc, A manual clip after a
/// switch); our own.
const SECOND_PART_LEAST: TimeSpan = TimeSpan::from_secs(5);
/// How far ahead `flush_policy` looks: past every post-roll, fight span and watch, and past the
/// ring limit of the longest replay buffer (20 min).
const FLUSH_AHEAD: TimeSpan = TimeSpan::from_secs(3600);

/// A manual clip of the window up to `at` (module doc, Clips): the holder's part, and the
/// previous holder's when that run was parked inside the window (module doc, A manual clip after
/// a switch). When the holder's newest stretch began after `at`, the previous holder's part is
/// cut only if the holder's ring serves nothing at `at`: an older stretch of the holder that
/// does was on screen then.
pub(super) fn save_manual(
    control: &mut Control,
    length: Option<TimeSpan>,
    at: Timestamp,
) -> Result<(), String> {
    let holder = control.holder().ok_or_else(no_game)?;
    let source = ClipSource::Manual { length, at };
    let window = plan_clip(source, &control.runs[holder].settings.recording, &EventLog::default());
    let began = control.runs[holder].live.as_ref().map(Live::began);
    let own = save(control, holder, source, Cut { anchor: at, least: None });
    // A retarget moves the holder's stretch too; only a park of another run inside the window
    // is a switch away from it.
    let previous = previous_holder(control, holder)
        .filter(|(parked, _)| *parked > window.start)
        .filter(|_| began.is_some_and(|began| began <= at || own.is_err()))
        .map(|(_, previous)| previous);
    let Some(previous) = previous else { return own.map(drop) };
    let Some(anchor) = control.runs[previous].live.as_ref().map(Live::began) else {
        return own.map(drop);
    };
    // The same window, cut from the previous holder's ring.
    let part = ClipSource::Manual { length: Some(at.since(window.start)), at };
    let theirs = save(control, previous, part, Cut { anchor, least: Some(SECOND_PART_LEAST) });
    if let Err(reason) = &theirs {
        tracing::warn!("the previous game's part of a manual clip was not saved: {reason}");
    }
    match (own, theirs) {
        (Ok(_), _) | (_, Ok(Saved::Clip(_))) => Ok(()),
        (Err(reason), _) => Err(reason),
    }
}

/// The run whose buffer was parked last, other than the holder's at `holder`, with when it
/// parked (module doc, A manual clip after a switch).
fn previous_holder(control: &Control, holder: usize) -> Option<(Timestamp, usize)> {
    let parked = |(at, run): (usize, &Run)| {
        let since = run.live.as_ref().and_then(Live::parked_since)?;
        (at != holder).then_some((since, at))
    };
    control.runs.iter().enumerate().filter_map(parked).max()
}

/// The holder's bookmark at `at`: a marker, never its policy's event (module doc, Events),
/// with the words of the add-on that set it.
pub(super) fn bookmark(
    control: &mut Control,
    at: Timestamp,
    label: Option<String>,
) -> Result<(), String> {
    let holder = control.holder().ok_or_else(no_game)?;
    let event = Event::new(&BOOKMARK, at, EventSource::Hotkey);
    control.runs[holder].events.push(event);
    control.recording.iter().for_each(|(_, recording)| recording.mark(event));
    if let Some(label) = label {
        control.recording.iter().for_each(|(_, recording)| recording.label(at, label.clone()));
        control.runs[holder].events.label(at, label);
    }
    Ok(())
}

/// What the code of `game` said of a payload received at `at` (module doc, Events).
pub(super) fn gsi_said(control: &mut Control, game: &GameId, said: Said, at: Timestamp) {
    let routed = push_routes(control, game);
    let (round, step) = (said.round, said.step);
    let mut events = Vec::new();
    control.gsi.feed(game, said, at, |event| events.push(event));
    let holder = control.front.holder().cloned();
    let Control { facets, gsi, recording, .. } = control;
    let began = facets.follow(game, at, |kind| gsi.facet(game, kind));
    tell_recording(recording.as_ref(), holder.as_ref(), (game, at), began);
    follow_opening(control, game, at);
    let Some(run) = routed else { return };
    if !control.gsi.admits(game, &control.runs[run].settings.integrations) {
        return;
    }
    if let Some(round) = round {
        on_round(control, run, round, at);
    }
    control.known.reads(step);
    for event in events {
        on_source_event(control, run, GameSource::LocalApiPush, event);
    }
    control.known.reads(None);
}

/// An update of a poll thread, received at `at` (module doc, Events).
pub(super) fn poll_update(control: &mut Control, update: &PollUpdate, at: Timestamp) {
    let routed = poll_routes(control, update.game());
    let mut events = Vec::new();
    let mut failure = None;
    let fail = |what: &str, reason| failure = Some((what.to_owned(), reason));
    control.polls.take(update, at, |event| events.push(event), fail);
    let holder = control.front.holder().cloned();
    let Control { facets, polls, recording, .. } = control;
    let game = update.game();
    let began = facets.follow(game, at, |kind| polls.facet(game, kind));
    tell_recording(recording.as_ref(), holder.as_ref(), (game, at), began);
    // An API that is silent states nothing: the match may go on.
    if matches!(update, PollUpdate::Said(..)) {
        follow_opening(control, game, at);
    }
    let Some(run) = routed else { return };
    if let Some((what, reason)) = failure {
        control.fail(&what, reason);
    }
    control.known.reads(if let PollUpdate::Said(_, said) = update { said.step } else { None });
    for event in events {
        on_source_event(control, run, GameSource::LocalApiPoll, event);
    }
    control.known.reads(None);
}

/// Starts and stops the poll threads for the runs' games (module doc, The detector and poll
/// switches).
pub(super) fn follow_polls(control: &mut Control) {
    let wanted: Vec<_> = control
        .runs
        .iter()
        .flat_map(|run| poll::wanted(control.catalog.by_id(run.game()), &run.settings.auto_clips))
        .collect();
    let (sender, clock) = (control.sender.clone(), control.clock.clone());
    let codes = control.codes.clone();
    let start = |game: &'static Game, def| {
        let now = clock.clone();
        let sink = poll_sink(sender.clone(), clock.clone());
        PollThread::start(game.game_id(), def, codes(game), move || now.now(), sink)
    };
    let mut failures = Vec::new();
    control.polls.follow(&wanted, start, |what, reason| failures.push((what.to_owned(), reason)));
    for (what, reason) in failures {
        control.fail(&what, reason);
    }
}

/// A poll thread's sink: each update stamped on arrival into the control channel (crate
/// `poll`, Not a pipeline thread).
fn poll_sink(
    sender: SyncSender<ControlMessage>,
    clock: SharedClock,
) -> impl FnMut(PollUpdate) + Send + 'static {
    move |update: PollUpdate| {
        let message = ControlMessage::Poll(Box::new(update), clock.now());
        if let Err(TrySendError::Full(ControlMessage::Poll(update, _))) = sender.try_send(message) {
            tracing::warn!(
                "the control thread is behind; a poll update was dropped: {}",
                poll::label(update.game())
            );
        }
    }
}

/// Names the game of the run at `run` to its trigger policy, with the kinds it declares (module
/// doc, A run's game for its policy).
pub(super) fn name_game(control: &mut Control, run: usize) {
    let game = control.runs[run].game().clone();
    let events = control.scope.integration(&game).map_or(&[][..], |game| game.events);
    control.runs[run].policy.set_game(Some((game, events)));
}

/// An event of the detector of a run of `game` (module doc, Events).
pub(super) fn detected(control: &mut Control, game: &GameId, event: Event) {
    if let Some(run) = control.run_of(game).filter(|run| detector_runs(control, *run)) {
        on_source_event(control, run, GameSource::ScreenRules, event);
    }
}

/// Switches each running pipeline's detector with the settings (module doc, The detector and
/// poll switches).
pub(super) fn follow_detector(control: &Control) {
    for (at, run) in control.runs.iter().enumerate() {
        if let Some(live) = run.live.as_ref() {
            live.set_detector(detector_runs(control, at));
        }
    }
}

/// The run of `game` whose push events it routes (module doc, Events).
fn push_routes(control: &Control, game: &GameId) -> Option<usize> {
    let run = control.run_of(game)?;
    let installed = control.runs[run].settings.integrations.installed.contains(game);
    let profile = control.catalog.by_id(game)?;
    (installed && profile.has_source(GameSource::LocalApiPush)).then_some(run)
}

/// The run of `game` whose poll events it routes (module doc, Events).
fn poll_routes(control: &Control, game: &GameId) -> Option<usize> {
    let run = control.run_of(game)?;
    let profile = control.catalog.by_id(game)?;
    poll::runs_for(profile, &control.runs[run].settings.auto_clips).then_some(run)
}

/// Whether the game of the run at `run` runs its detector (module doc, Events).
pub(super) fn detector_runs(control: &Control, run: usize) -> bool {
    let run = &control.runs[run];
    let game = control.catalog.by_id(run.game());
    let integration = control.scope.integration(run.game());
    game.is_some_and(|game| detect::runs_for(game, integration, &run.settings))
}

/// An event of the run at `run`: a marker of the holder's running recording, else the run's
/// policy's (module doc, A long recording marks instead of clipping); the recent events keep it
/// either way.
fn on_event(control: &mut Control, run: usize, event: Event) {
    advance_rounds(control, run, event.time);
    control.runs[run].events.push(event);
    control.known.saw(control.runs[run].game(), event);
    let recording = control.recording.as_ref().filter(|_| control.holder() == Some(run));
    match recording {
        Some((_, recording)) => recording.mark(event),
        None => decide(control, run, |policy| policy.on_event(&event)),
    }
}

/// An event of `source` of the game of the run at `run`: routed, logged, and its time kept for
/// the integration status (`integrations`, Last event).
pub(super) fn on_source_event(control: &mut Control, run: usize, source: GameSource, event: Event) {
    let game = control.runs[run].game().clone();
    if !admitted(control, run) {
        return;
    }
    tracing::info!(
        "event: {} from {}, {} %, at {:.3} s",
        event.kind.def().words.one.source(),
        source.label(control.catalog.name_of(&game)),
        event.confidence.as_percent(),
        seconds(event.time)
    );
    on_event(control, run, event);
    integrations::saw(control, &game, source, event.time);
}

/// Runs one step of the trigger policy of the run at `run` and logs every decision of it that
/// makes no clip, read from the policy's counters (module doc, Log).
fn decide<T>(control: &mut Control, run: usize, step: impl FnOnce(&mut TriggerPolicy) -> T) -> T {
    let policy = &mut control.runs[run].policy;
    let before = policy.stats();
    let result = step(policy);
    log_no_clip(before, policy.stats());
    result
}

/// One line per decision of the policy between `before` and `after` that makes no clip.
fn log_no_clip(before: PolicyStats, after: PolicyStats) {
    for _ in before.no_target..after.no_target {
        tracing::info!(
            "a fight made no auto clip: no target of it is on and its kills are no chosen tier"
        );
    }
    for _ in before.groups_dropped..after.groups_dropped {
        tracing::info!("an auto clip was dropped: more than 4 waited to be saved");
    }
    for _ in before.cooldown_skipped..after.cooldown_skipped {
        tracing::info!("an event in the cooldown after the last auto clip stays a marker");
    }
    for _ in before.too_long..after.too_long {
        tracing::info!("a run made no auto clip: it is longer than the replay buffer holds");
    }
}

/// A time in the log: QPC seconds (module doc, Log).
fn seconds(at: Timestamp) -> f64 {
    at.since(Timestamp::default()).as_secs_f64()
}

/// Saves every auto clip of every run that is due at `now`, each game within its auto clips per
/// day (module doc, Auto clips per day).
pub(super) fn poll_policies(control: &mut Control, now: Timestamp) {
    for run in 0..control.runs.len() {
        poll_policy(control, run, now);
    }
}

/// Saves every auto clip of the run at `run` that is due at `now`.
fn poll_policy(control: &mut Control, run: usize, now: Timestamp) {
    let local_now = control.local_now();
    control.budget.roll(local_now);
    advance_rounds(control, run, now);
    while let Some(request) = decide(control, run, |policy| policy.poll(now)) {
        save_auto(control, run, &request);
    }
}

/// Saves every pending auto clip of the run at `run` now, with what its ring holds: the next
/// step ends what they wait for, or the policy is replaced (module doc, Pending auto clips).
pub(super) fn flush_policy(control: &mut Control, run: usize) {
    let far = control.clock.now() + FLUSH_AHEAD;
    poll_policy(control, run, far);
}

fn save_auto(control: &mut Control, run: usize, request: &ClipRequest) {
    if let Err(reason) = cut_auto(control, run, request) {
        control.fail(SAVE_CLIP.get(), reason);
    }
}

/// Cuts the auto clip `request` of the run at `run`: a due one of its policy, or one of its
/// match report (`super::report`, The cut).
pub(super) fn cut_auto(
    control: &Control,
    run: usize,
    request: &ClipRequest,
) -> Result<Saved, String> {
    tracing::info!(
        "an auto clip is due: {:.1} s from {:.3} s to {:.3} s, {} events",
        request.end.since(request.start).as_secs_f64(),
        seconds(request.start),
        seconds(request.end),
        request.markers.len()
    );
    let held = &control.runs[run];
    if !held.session.buffering() {
        tracing::info!("an auto clip was skipped: the replay buffer is off");
        return Ok(Saved::Skipped);
    }
    // A run's clip must hold its start, else it shows its first event (module doc, Stretches).
    let first = request.markers.first().map(|event| event.time);
    let anchor = request.holds.or(first).unwrap_or(request.end);
    let saved = match held.live {
        None => Ok(Saved::NotOnScreen),
        Some(_) => save(control, run, ClipSource::Auto(request), Cut { anchor, least: None }),
    };
    if saved == Ok(Saved::NotOnScreen) {
        let kind =
            request.markers.first().map_or("event", |event| event.kind.def().words.one.source());
        tracing::info!(
            "an auto clip was skipped: {} {kind}, not on screen",
            control.catalog.name_of(held.game())
        );
    }
    saved
}

/// How a clip is cut from its run's ring (module doc, Stretches).
#[derive(Clone, Copy, Debug)]
struct Cut {
    /// The moment the clip must show: its stretch is the one that holds it, else the first that
    /// begins after it inside the window.
    anchor: Timestamp,
    /// The shortest clip worth saving; a shorter one is skipped (module doc, A manual clip after a
    /// switch).
    least: Option<TimeSpan>,
}

/// What became of a clip that failed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Saved {
    /// It went to the disk thread, under this id.
    Clip(ClipId),
    /// The ring holds no picture of its moment: the run's game was not on screen.
    NotOnScreen,
    /// Skipped by a rule of its own, logged: a run's start the ring no longer holds, a part
    /// shorter than its least.
    Skipped,
}

/// Logs a clip cut short of its window: at a switch (module doc, Stretches), or an auto clip
/// whose start the ring no longer held.
fn tell_cut(
    (control, game): (&Control, &GameId),
    live: &Live,
    (start, end): (Timestamp, Timestamp),
    (cut_start, cut_end): (Timestamp, Timestamp),
    kind: ClipKind,
) {
    let parked_inside = live.parked_since().is_some_and(|parked| end > parked);
    let began_inside = live.began() > start;
    let switched =
        (cut_end < end && parked_inside) || (cut_start > start && (began_inside || parked_inside));
    if switched {
        tracing::info!(
            "a clip of {} was cut at a switch: it holds only the stretch the game was on screen",
            control.catalog.name_of(game)
        );
    } else if kind == ClipKind::Auto && cut_start > start {
        tracing::warn!(
            "an auto clip starts {} after its window: the replay buffer no longer held its start",
            cut_start.since(start)
        );
    }
}

fn save(control: &Control, run: usize, source: ClipSource<'_>, cut: Cut) -> Result<Saved, String> {
    let held = &control.runs[run];
    let (settings, game) = (&held.settings, held.game());
    let Some(live) = held.live.as_ref() else {
        return Err(BUFFER_OFF.get().to_owned());
    };
    if !held.session.buffering() {
        return Err(BUFFER_OFF.get().to_owned());
    }
    let (holds, limit) = match source {
        ClipSource::Auto(request) => {
            let budget = settings.auto_clips.daily_budget(game);
            (request.holds, control.budget.used_up(game, budget, control.local_now()))
        }
        ClipSource::Manual { .. } => (None, None),
    };
    let ClipPlan { start, end, kind, events, labels, title } =
        plan_clip(source, &settings.recording, &held.events);
    // One read of the tracks and the packets, so a size change between them cannot pair the
    // old video spec with the new packets (`crate::ring`, Generations).
    let (tracks, snapshot) = match live.ring().clip(live.specs(), start, end, cut.anchor) {
        Ok(clip) => clip,
        // An auto clip anchored where the ring holds no stretch, or of a buffer whose stages
        // parked before its first keyframe (module doc, Stretches).
        Err(ClipGap::Nothing | ClipGap::NoVideo) if kind == ClipKind::Auto => {
            return Ok(Saved::NotOnScreen);
        }
        Err(ClipGap::NoVideo) => return Err(t!("clip.buffer_empty").to_owned()),
        Err(ClipGap::Nothing) => {
            return Err(t!("clip.not_held").to_owned());
        }
    };
    if let Some(run) = holds.filter(|run| snapshot.start() > *run) {
        tracing::info!(
            "an auto clip was skipped: the replay buffer starts {} after the run's start",
            snapshot.start().since(run)
        );
        return Ok(Saved::Skipped);
    }
    let length = snapshot.end().since(snapshot.start());
    if let Some(least) = cut.least.filter(|least| length < *least) {
        tracing::info!(
            "the part of {} was not saved: {length} of it, less than {least}",
            control.catalog.name_of(game)
        );
        return Ok(Saved::Skipped);
    }
    tell_cut((control, game), live, (start, end), (snapshot.start(), snapshot.end()), kind);
    let facets = control.facets.within(game, start, end);
    let known = match source {
        ClipSource::Auto(request) => match request.markers.last() {
            Some(event) => control.known.of_event(game, event),
            None => control.known.at(game, end),
        },
        ClipSource::Manual { at, .. } => control.known.at(game, at),
    };
    let mut draft = Draft { title, facets, known, ..control.draft(game, settings, kind) };
    if kind == ClipKind::Auto {
        draft.created = control.wall_at(end);
    }
    let id = draft.id;
    if live.rate_changed().is_some_and(|changed| snapshot.start() < changed) {
        draft.bitrate = None;
    }
    let input = control
        .input_for(&settings.recording)
        .and_then(|reader| ClipInput::copy(reader, snapshot.start(), snapshot.end()));
    let job = ClipJob {
        snapshot,
        tracks,
        draft,
        events,
        labels,
        input,
        paths: control.paths.clone(),
        utc_offset_minutes: platform::utc_offset_minutes(),
    };
    let job = match limit {
        Some(limit) => DiskJob::Limited(Box::new(job), limit),
        None => DiskJob::Clip(Box::new(job)),
    };
    if control.disk.submit(job) { Ok(Saved::Clip(id)) } else { Err(t!("clip.waiting").to_owned()) }
}

pub(super) fn disk_report(control: &mut Control, report: DiskReport) {
    match report {
        DiskReport::Clip { id, kind, result: Ok(clip) } => {
            control.disk.reported(id);
            report::cut_reported(control, id);
            follow_clips_folder(control, clip.fell_back.as_ref());
            saved(control, &clip.entry, kind);
        }
        DiskReport::Clip { id, result: Err(reason), .. } => {
            control.disk.reported(id);
            report::cut_reported(control, id);
            tracing::warn!("clip {id} was not written");
            control.fail(SAVE_CLIP.get(), reason);
        }
        DiskReport::Recovered(Ok(entry)) => {
            tracing::info!(
                "a recording a crash left behind was recovered: {}",
                entry.video_path.display()
            );
            saved(control, &entry, ClipKind::Recording);
        }
        DiskReport::Recovered(Err(reason)) => {
            tracing::warn!("a recording a crash left behind was not recovered: {reason}");
        }
        DiskReport::Today { day, held } => {
            let local_now = control.local_now();
            control.budget.set(day, held, local_now);
        }
        DiskReport::UsedUp { id, game, held, limit } => {
            control.disk.reported(id);
            report::cut_dropped(control, &game);
            tracing::info!(
                "an auto clip was dropped: the auto clips per day of {} are used up, the library \
                 holds {held} of today's and the limit is {limit}",
                game.as_str()
            );
        }
        DiskReport::Ended => control.disk.take_end(),
    }
}

/// The clips folder's issue after a written clip (module doc, The clips folder).
fn follow_clips_folder(control: &mut Control, fell_back: Option<&FellBack>) {
    let issue = fell_back.map(|fell_back| HealthIssue::ClipsFolderUnavailable {
        folder: fell_back.clips_dir.clone(),
        fallback: fell_back.fallback_dir.clone(),
    });
    control.health.set_clips_folder(issue);
}

/// Announces a written file.
pub(super) fn saved(control: &mut Control, entry: &ClipEntry, kind: ClipKind) {
    StageCounters::bump(&control.counters.clips_saved);
    if kind == ClipKind::Auto {
        let local_now = control.local_now();
        control.budget.add(&entry.sidecar.game, entry.size, local_now);
    }
    tracing::info!("saved {}", entry.video_path.display());
    control.addons.tell_saved(&entry.video_path);
    (control.sink)(PipelineEvent::ClipSaved {
        id: entry.id,
        video_path: entry.video_path.clone(),
        kind,
    });
}

#[cfg(test)]
#[path = "clips_tests.rs"]
mod tests;
