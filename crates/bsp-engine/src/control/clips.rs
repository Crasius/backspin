//! Clips and events on the control thread, each of the run of its game.
//!
//! - **Clips.** A manual clip (`SaveClip`, the holder's run) and an auto clip (a request of a run's
//!   policy) both become a plan (`crate::clips::window`), a ring snapshot of the plan's window from
//!   the run's replay buffer, running or parked (`live`, Park), once its last moment is there, and
//!   a job for the disk thread ([`cuts`]); the control thread waits for nothing. A clip needs the
//!   run's replay buffer on and its encoder's first sequence header. An auto clip that comes due
//!   while the run's buffer is off is skipped (logged); one whose moment the run's ring holds no
//!   picture of (the run never held the capture, its stages parked before their first keyframe, its
//!   buffer was released, or the moment lies where its game was not on screen) is skipped with one
//!   info line that names the game, the kind and "not on screen", never a `CommandFailed`. A manual
//!   clip without a length takes the clip length of the holder's game. A clip that starts before
//!   the pipeline's last rate change names its measured bitrate in the sidecar (`live::changes`,
//!   Sidecars). While the run's game records input, the clip's input is copied out of the input log
//!   right after the snapshot and travels with the job (`crate::clips::input`). The sidecar's game
//!   and name, the file name and the game's clips folder are the run's.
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
//!   is at least 5 s long (`cuts::SECOND_PART_LEAST`): "save the last 30 s" three seconds after
//!   tabbing away from a play still saves the play. A hotkey before the resumed stage's first
//!   keyframe saves the previous holder's part alone. The part is anchored where the previous
//!   holder's newest stretch began, so it is that stretch's. A window that ends before the holder's
//!   newest stretch began and that an older stretch of the holder serves is that stretch's alone:
//!   the holder was on screen then.
//! - **Pending auto clips.** Before a session step that ends a run's ring, its buffer or its game,
//!   and before a parked buffer is released, every pending auto clip of the run is cut at once with
//!   what its ring holds ([`flush_policy`]; `effects`, Pending auto clips first): the session is
//!   still the one they were made in, so a session that was buffering saves them and any other
//!   skips them (logged). A settings change that replaces a run's policy cuts them the same way
//!   first.
//! - **Events** belong to the game their source names, never to the holder by inference: push
//!   events (only while a run of the payload's game exists, the game has the push source and the
//!   user installed it, `push_routes`), poll events (only while a run of the update's game exists
//!   and runs its poll source, module `sources::polls`), highscores of the stats-files sources
//!   (module `stats`), detector events (the game is in the detector's message; only while a run of
//!   it exists and runs its detector, `detect::runs_for`, so an event still in the channel from a
//!   run that ended or a setting before is dropped) go to that run's recent events (markers of
//!   manual clips), and to its trigger policy or, while the run holds a running recording, to the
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
//!   and with every new policy (new settings, new rules of the game), never per event; the kinds come
//!   from the game's integration (`super::Scope::integration`), none for a game without one, and
//!   those it declared earlier in the run stay ([`super::run::Run::kinds`]).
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
//!   turn it without a restart; the poll threads follow then and after every change of the runs
//!   (`sources::polls`). Whether it reads numbers follows the game's code after each of its
//!   payloads, and only in a match whose auto clips are on ([`follow_look`]).
//! - **Numbers.** What a detector read as numbers goes to the thread that asks the game's code
//!   (`sources::push`), in its order among the payloads; what the code says of it comes back like
//!   the word on a payload ([`counted`]).
//! - **Auto clips per day.** A due auto clip of a game whose count, with its clips that still wait for
//!   the disk, is under its limit is cut as always. One whose count is used up is cut too and goes to
//!   the disk thread with the limit: the library decides there, so clips the user deleted free the
//!   limit and the control thread reads no disk (`crate::clips::budget`).
//! - **Dates.** An auto clip is dated at its window's end, not at its cut: a match report's clips
//!   are cut after the match (`super::report`), and a live one moves by its post-roll's
//!   poll delay, under a second.
//! - **Disk reports**, also those of clips an engine before this one queued
//!   (`crate::clips::disk::writes`). A written clip is announced (`ClipSaved`), counted, and an auto clip's bytes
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
pub(crate) mod cuts;
mod facts;

use std::sync::Arc;

use bsp_i18n::t;
use bsp_integration::Said;
use bsp_model::clip::{ClipKind, Facet};
use bsp_model::control::PipelineEvent;
use bsp_model::detect::Counts;
use bsp_model::event::{BOOKMARK, Event, EventSource};
use bsp_model::game::{GameId, GameSource};
use bsp_model::stats::HealthIssue;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_policy::{ClipRequest, PolicyStats, TriggerPolicy};
use bsp_store::library::{ClipEntry, FellBack};

use crate::clips::disk::DiskReport;
use crate::detect;
use crate::stats::StageCounters;

use self::course::on_round;
pub(super) use self::course::{follow_opening, match_stated, run_played, tell_recording};
#[cfg(test)]
pub(super) use self::cuts::save_manual;
use self::cuts::{Cut, SAVE_CLIP, Saved};
pub(super) use self::facts::round_stated;
use self::facts::{admitted, advance_rounds};
use super::session::no_game;
use super::{Control, integrations, late, report};

/// How far ahead `flush_policy` looks: past every post-roll, fight span and watch, and past the
/// ring limit of the longest replay buffer (20 min).
const FLUSH_AHEAD: TimeSpan = TimeSpan::from_secs(3600);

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
    let Control { facets, gsi, .. } = control;
    let began = facets.follow(game, at, |kind| gsi.facet(game, kind)).map(<[Facet]>::to_vec);
    tell_recording(control, (game, at), began);
    follow_opening(control, game, at);
    let Some(run) = routed else { return };
    follow_look(control, run);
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

/// Names the game of the run at `run` to its trigger policy, with the kinds it declares (module
/// doc, A run's game for its policy).
pub(super) fn name_game(control: &mut Control, run: usize) {
    let game = control.runs[run].game().clone();
    let declared = control.scope.integration(&game).map_or(&[][..], |game| game.events);
    let run = &mut control.runs[run];
    run.kinds.retain(|old| declared.iter().all(|own| own.id != old.id));
    run.kinds.splice(..0, declared.iter().copied());
    run.policy.set_game(Some((game, &run.kinds)));
}

/// An event of the detector of a run of `game` (module doc, Events).
pub(super) fn detected(control: &mut Control, game: &GameId, event: Event) {
    if let Some(run) = control.run_of(game).filter(|run| detector_runs(control, *run)) {
        on_source_event(control, run, GameSource::ScreenRules, event);
    }
}

/// The numbers a detector of a run of `game` read, and the form they stand in (module doc,
/// Numbers).
pub(super) fn counted(control: &mut Control, game: &GameId, (counts, form): (Counts, &Arc<str>)) {
    if push_routes(control, game).is_some_and(|run| detector_runs(control, run)) {
        control.gsi.counted(game, form);
        control.payloads.seen(game, counts);
    }
}

/// Switches each running pipeline's detector with the settings (module doc, The detector and
/// poll switches).
pub(super) fn follow_detector(control: &Control) {
    for (at, run) in control.runs.iter().enumerate() {
        if let Some(live) = run.live.as_ref() {
            live.set_detector(detector_runs(control, at));
        }
        follow_look(control, at);
    }
}

/// Lets the detector of the run at `run` read the numbers its game's code wants, or stops it.
fn follow_look(control: &Control, run: usize) {
    let run = &control.runs[run];
    if let Some(live) = run.live.as_ref() {
        live.set_look(control.gsi.wants_counts(run.game(), &run.settings.integrations));
    }
}

/// The run of `game` whose push events it routes (module doc, Events).
fn push_routes(control: &Control, game: &GameId) -> Option<usize> {
    let run = control.run_of(game)?;
    let installed = control.runs[run].settings.integrations.installed.contains(game);
    let profile = control.catalog.by_id(game)?;
    (installed && profile.has_source(GameSource::LocalApiPush)).then_some(run)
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
    match late::marked(control, control.runs[run].game()) {
        Some(recording) => recording.mark(event),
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
        let heard = late::heard(control, control.runs[run].game(), now);
        poll_policy(control, run, (heard, now));
    }
}

/// Saves every auto clip of the run at `run` that is due at `now`, its game heard up to `heard`
/// (`super::late`, Auto clips).
fn poll_policy(control: &mut Control, run: usize, (heard, now): (Timestamp, Timestamp)) {
    let local_now = control.local_now();
    control.budget.roll(local_now);
    advance_rounds(control, run, heard);
    while let Some(request) = decide(control, run, |policy| policy.poll_heard(heard, now)) {
        save_auto(control, run, &request);
    }
}

/// Saves every pending auto clip of the run at `run` now, with what its ring holds: the next
/// step ends what they wait for, or the policy is replaced (module doc, Pending auto clips).
pub(super) fn flush_policy(control: &mut Control, run: usize) {
    let far = control.clock.now() + FLUSH_AHEAD;
    poll_policy(control, run, (far, far));
}

fn save_auto(control: &mut Control, run: usize, request: &ClipRequest) {
    if let Err(reason) = cut_auto(control, run, request) {
        control.fail(SAVE_CLIP.get(), reason);
    }
}

/// Cuts the auto clip `request` of the run at `run`: a due one of its policy, or one of its
/// match report (`super::report`, The cut).
pub(super) fn cut_auto(
    control: &mut Control,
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
    if !control.runs[run].session.buffering() {
        tracing::info!("an auto clip was skipped: the replay buffer is off");
        return Ok(Saved::Skipped);
    }
    // A run's clip must hold its start, else it shows its first event (module doc, Stretches).
    let first = request.markers.first().map(|event| event.time);
    let anchor = request.holds.or(first).unwrap_or(request.end);
    if control.runs[run].live.is_some() {
        return cuts::save_auto(control, run, request, Cut { anchor, least: None });
    }
    let kind = request.markers.first().map_or("event", |event| event.kind.def().words.one.source());
    let name = control.catalog.name_of(control.runs[run].game());
    tracing::info!("an auto clip was skipped: {name} {kind}, not on screen");
    Ok(Saved::NotOnScreen)
}

pub(super) fn disk_report(control: &mut Control, report: DiskReport) {
    match report {
        DiskReport::Clip { id, kind, result: Ok(clip) } => {
            report::cut_reported(control, id);
            follow_clips_folder(control, clip.fell_back.as_ref());
            saved(control, &clip.entry, kind);
            if let Some(loss) = clip.end_missing {
                let reason = t!("clip.end_missing", reason = loss.reason());
                control.fail(SAVE_CLIP.get(), reason);
            }
        }
        DiskReport::Clip { id, result: Err(reason), .. } => {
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
        DiskReport::UsedUp { game, held, limit, .. } => {
            report::cut_dropped(control, &game);
            tracing::info!(
                "an auto clip was dropped: the auto clips per day of {} are used up, the library \
                 holds {held} of today's and the limit is {limit}",
                game.as_str()
            );
        }
        DiskReport::Done => {}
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
    control.addons.tell_saved(entry);
    (control.sink)(PipelineEvent::ClipSaved {
        id: entry.id,
        video_path: entry.video_path.clone(),
        kind,
    });
}

#[cfg(test)]
#[path = "clips_tests.rs"]
mod tests;
