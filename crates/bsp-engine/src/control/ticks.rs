//! What the control thread does on every wake, by its own clock.
//!
//! - **Watcher** (every 1.5 s, `GameWatcher::scan_all` decides): each game seen begins its run
//!   or retargets it; a detected game is remembered first (`games`, Remembering). A retarget is
//!   the same game with another process or window, or, for monitor capture, another monitor;
//!   window capture follows its window across monitors. The holder's stages park and resume on
//!   the new target, so its replay buffer stays; another run only takes the sighting, which its
//!   next resume captures (`effects`, Retarget). A game gone ends its run. Only a game
//!   that was not running begins a run beside a full set and so ends another; a game whose run a
//!   third game ended waits (`run::front`, Room): its sightings only update the sighting its run
//!   will begin with, and it begins its run once there is room (the longest waiting first) or
//!   when the focus held on it (Focus and holder). The poll sources (`crate::poll`) and the stats-files sources (`crate::stats_files`) follow the
//!   runs. The switched-off game the scan saw goes into the status (`games`, Switched off). The
//!   log says `game seen` for a new run only, and names a retarget with what changed (process,
//!   window, monitor) and the pid; a sighting that changes nothing the capture uses (its
//!   elevation, or its monitor under window capture) is logged at debug. A new run or a new
//!   process of a run's game restarts the time its push integrations may stay silent
//!   (`crate::gsi`, Silent): a new process reads the config file again. A remembered found game
//!   whose process ended with a missed check (`WatchEvent::CheckMissed`) takes one strike
//!   (`bsp_model::game::strike`): its record goes to the recorder as `GameRemembered` with its
//!   misses, and at the third it leaves the list and the catalog.
//! - **Focus and holder** (every wake): while two or more runs exist, one read of the running
//!   game in front (`super::Scope::focus`: two user32 queries, AC-03; a test's script). A waiting
//!   game the focus held on for `FOCUS_HOLD` begins its run, ending the run that held the capture
//!   least recently, never the holder; then the capture goes to the run the holder rule names
//!   (`run::front`; `effects`, Holder). With one run nothing is read.
//! - **Stopped poll threads** (every wake): one that ended is joined and logged, and the poll
//!   sources follow again, so an API that waited for its old thread starts (`crate::poll`, Stop).
//! - **A stats watch that did not start** (every wake): tried again once its wait is over
//!   (`crate::stats_files`, The folder).
//! - **Policies** (every wake while a game runs, at least 4 Hz): each run's due auto clips are
//!   saved, a parked run's from its parked ring.
//! - **Match reports** (every wake): a finished match's report is fetched and its clips are cut,
//!   two at a time (`report`).
//! - **Parked buffers** (every wake): a run's buffer parked for its buffer length is released,
//!   its pending clips cut first (`effects`, Release).
//! - **The ring's budget** (every wake): a smaller budget that waited for the packets of a
//!   higher bitrate to leave is taken once its time came (`live::changes`, Ring).
//! - **A refused rate control** (every wake): the holder's pipeline restarts on its settings
//!   (`live::changes`, Rate control).
//! - **Display colour** (every wake): the holder's capture reads its display's colour mode and
//!   levels again, and is rebuilt when they changed, only when the colour watch says so
//!   ([`bsp_capture::ColourWatch`]: Windows' colour event for the game's monitor, which wakes
//!   this thread with [`ControlMessage::Colour`](super::ControlMessage), or the watcher's
//!   sighting of the game on another monitor; `bsp_capture` module `session`, Colour). Nothing
//!   reads the display on a timer; a parked run's capture is read at its resume.
//! - **Health and status** (1 Hz): the issues ([`HealthMonitor`](crate::health::HealthMonitor))
//!   of the holder's pipeline and of every run's push integrations, the statistics and the
//!   holder's state with every running game beside it; `StatusChanged` when the state (its
//!   elapsed time aside), the game's process, the running games or an issue changed. Every
//!   status publish ends with the integration status (`integrations`, Sending). A stuck or black
//!   capture is rebuilt on the tick its rebuild falls due (`crate::health`, Rebuild), and so is
//!   one whose window has a new size and stands still (`bsp_capture`'s `size`); the rebuild blocks
//!   this thread for the session setup, which `bsp_capture::session` allows on a control thread.
//! - **Disk space** (every 30 s, and at once after a change of the settings): the free space of
//!   the clips volume against `config::disk_low_threshold` of the sum of the runs' ring budgets
//!   (a parked buffer keeps its file, and a released one may start again with the next hold of
//!   the capture), or of the sent settings' budget while no game runs.
//! - **Push integrations** (every 30 s while the listener's port is taken): the listener tries
//!   again (`crate::gsi`).

use bsp_capture::{GameSighting, GameWatcher, WatchEvent};
use bsp_model::control::{PipelineEvent, PipelineStatus, RunningGame};
use bsp_model::game::{GameId, STRIKES, Strike, strike};
use bsp_model::settings::{CaptureSource, HotkeyAction, Settings};
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::ByteSize;

use crate::audio::AudioTracks;
use crate::config;
use crate::health::HealthInputs;
use crate::platform;

use super::live::{self, Live};
use super::run::front::MAX_RUNS;
use super::session::Input;
use super::{
    Control, DISK_EVERY, clips, cuts, effects, games, integrations, late, log_tail, meter, polls,
    report, settings, sources, stats,
};

const HEALTH_EVERY: TimeSpan = TimeSpan::from_secs(1);

pub(super) fn tick(control: &mut Control) {
    let now = control.clock.now();
    meter::tick(control, now);
    watch(control, now);
    follow_focus(control, now);
    if control.polls.reap() {
        polls::follow(control);
    }
    if control.stats.retry_due(now) {
        stats::follow(control);
    }
    if control.log.retry_due(now) {
        log_tail::follow(control);
    }
    cuts::follow(control);
    clips::poll_policies(control, now);
    report::tick(control, now);
    effects::release_parked(control, now);
    // A parked buffer takes its smaller budget too (`super::live`, Live changes); only the
    // holder's encoder runs to refuse a rate control.
    for live in control.runs.iter_mut().filter_map(|run| run.live.as_mut()) {
        live::changes::follow_budget(live, now);
        live::stages::flush(live);
    }
    let holder = control.holder();
    let live = holder.and_then(|at| control.runs[at].live.as_ref());
    let rate_refused = live.is_some_and(live::changes::rate_refused);
    if rate_refused {
        settings::rate_refused(control);
    }
    if now >= control.next_disk {
        control.next_disk = now + DISK_EVERY;
        check_disk(control);
    }
    if control.gsi.wants_retry()
        && now >= control.next_gsi_retry
        && let Some(sent) = control.sent.clone()
    {
        settings::apply_gsi(control, &sent);
    }
    if now >= control.next_health {
        control.next_health = now + HEALTH_EVERY;
        let changed = check_health(control, now);
        rebuild_capture(control, now);
        settle_capture(control, now);
        publish_status(control, now, changed);
    }
    follow_colour(control);
}

fn watch(control: &mut Control, now: Timestamp) {
    let events = control.watcher.as_mut().map(|w| w.scan_all(now)).unwrap_or_default();
    for event in events {
        late::watched(control, event, now);
    }
    // A run the catalog ended between scans makes room too.
    if control.runs.len() < MAX_RUNS && !control.waiting.is_empty() {
        admit_waiting(control, now);
        effects::follow_front(control, now);
        sources::follow(control);
        publish_status(control, now, false);
    }
    let switched_off = control.watcher.as_ref().and_then(GameWatcher::switched_off).cloned();
    games::follow_switched_off(control, switched_off, now);
}

/// Waiting games begin their runs while there is room (module doc, Watcher), the longest
/// waiting first.
fn admit_waiting(control: &mut Control, now: Timestamp) {
    while control.runs.len() < MAX_RUNS && !control.waiting.is_empty() {
        let sighting = control.waiting.remove(0);
        tracing::info!("{} gets its run again", sighting.game.as_str());
        if effects::begin_run(control, sighting, now).is_none() {
            return;
        }
    }
}

/// The focus poll and the holder (module doc, Focus and holder).
fn follow_focus(control: &mut Control, now: Timestamp) {
    let focused = if control.runs.len() >= 2 {
        control.scope.focus(control.watcher.as_mut(), now)
    } else {
        None
    };
    control.front.observe(focused, now);
    let begun = admit_focused(control, now);
    if effects::follow_front(control, now) || begun {
        if begun {
            sources::follow(control);
        }
        publish_status(control, now, true);
    }
}

/// A waiting game the focus held on begins its run now (`run::front`, Room); `true` when one
/// began.
fn admit_focused(control: &mut Control, now: Timestamp) -> bool {
    let Some(game) = control.front.focus_held(now) else { return false };
    let Some(at) = control.waiting.iter().position(|waiting| &waiting.game == game) else {
        return false;
    };
    let sighting = control.waiting.remove(at);
    tracing::info!("{} is in front: it gets its run again", sighting.game.as_str());
    effects::begin_run(control, sighting, now).is_some()
}

/// The runs follow what the watcher saw (module doc, Watcher).
pub(super) fn follow_watcher(control: &mut Control, event: WatchEvent, now: Timestamp) {
    match event {
        WatchEvent::GameSeen(sighting) => {
            let run = control.run_of(&sighting.game);
            let waits = control.waiting.iter_mut().find(|waiting| waiting.game == sighting.game);
            if let Some(at) = run {
                retarget(control, at, sighting, now);
            } else if let Some(waiting) = waits {
                // A waiting game's retarget ends no run; its run begins with this sighting.
                tracing::debug!("{} waits for a run", sighting.game.as_str());
                *waiting = sighting;
            } else {
                tracing::info!("game seen: {}", sighting.game.as_str());
                let _begun = effects::begin_run(control, sighting, now);
            }
        }
        WatchEvent::GameGone { game, .. } => {
            control.waiting.retain(|waiting| waiting.game != game);
            if let Some(at) = control.run_of(&game) {
                tracing::info!("game gone: {}", game.as_str());
                effects::end_run(control, at);
            }
        }
        WatchEvent::CheckMissed { game } => take_strike(control, &game),
    }
    admit_waiting(control, now);
    effects::follow_front(control, now);
    sources::follow(control);
    publish_status(control, now, false);
}

/// A remembered found game missed its check: one strike (module doc, Watcher).
fn take_strike(control: &mut Control, game: &GameId) {
    let Some(strike) = strike(&mut control.detected, game) else { return };
    let record = strike.game().clone();
    let removed = matches!(strike, Strike::Removed(_));
    let misses = record.misses;
    if removed {
        tracing::info!("{} missed its check {misses} times: it leaves the list", game.as_str());
    } else {
        tracing::info!("{} missed its check ({misses} of {STRIKES})", game.as_str());
    }
    (control.sink)(PipelineEvent::GameRemembered(record));
    if removed {
        games::rebuild_catalog(control);
    }
}

/// A new sighting of the game of the run at `at` (module doc, Watcher).
fn retarget(control: &mut Control, at: usize, sighting: GameSighting, now: Timestamp) {
    let run = &mut control.runs[at];
    let monitor_capture = run.settings.recording.capture == CaptureSource::Monitor;
    let id = sighting.game.as_str();
    let change = target_change(&run.sighting, &sighting, monitor_capture);
    if let Some(change) = &change {
        tracing::info!("retarget of {id}: {change}");
    } else {
        tracing::debug!("{id} changed nothing the capture uses");
    }
    if run.sighting.pid != sighting.pid {
        run.game_since = now;
    }
    run.sighting = sighting;
    if change.is_none() {
        return;
    }
    let what = HotkeyAction::ToggleReplayBuffer.label();
    if let Err(reason) = effects::apply_input(control, at, Input::NewTarget, what) {
        control.fail(what, reason);
    }
}

/// What a new sighting of a run's game changed in the capture target, `old -> new` (module
/// doc, Watcher): its process, its window and, for monitor capture, its monitor; `None` when
/// nothing of it changed, so the capture stays.
fn target_change(old: &GameSighting, new: &GameSighting, monitor_capture: bool) -> Option<String> {
    let process = (old.pid != new.pid).then(|| format!("process {} -> {}", old.pid, new.pid));
    let window =
        (old.hwnd != new.hwnd).then(|| format!("window {:#x} -> {:#x}", old.hwnd, new.hwnd));
    let monitor = (monitor_capture && old.monitor != new.monitor)
        .then(|| format!("monitor {:#x} -> {:#x}", old.monitor, new.monitor));
    let changes: Vec<String> = [process, window, monitor].into_iter().flatten().collect();
    if changes.is_empty() {
        return None;
    }
    let pid = if old.pid == new.pid { format!(" (pid {})", new.pid) } else { String::new() };
    Some(format!("{}{pid}", changes.join(", ")))
}

/// Re-decides the health issues; `true` when one came or went.
fn check_health(control: &mut Control, now: Timestamp) -> bool {
    let holder = control.holder().map(|at| &control.runs[at]);
    let live = holder.and_then(|run| run.live.as_ref());
    let audio = live.and_then(Live::audio);
    let lost_audio = audio.map(AudioTracks::lost_devices).unwrap_or_default();
    let encoder_failure = live.and_then(|l| l.encoder_health().failure());
    let capture = live.and_then(Live::capture_health);
    // The signal only explains a failing capture (`crate::health`), so it is asked only then.
    let exclusive_fullscreen = capture.is_some_and(|c| c.issue(now).is_some())
        && holder.is_some_and(|run| bsp_capture::exclusive_fullscreen(run.sighting.hwnd));
    // The holder's run first, so its silence is the one named.
    let mut holder_first = holder.into_iter().chain(control.runs.iter());
    let silent_integration = holder_first.find_map(|run| {
        let game = control.catalog.by_id(run.game())?;
        control.gsi.silent(Some((game, run.game_since)), now)
    });
    let inputs = HealthInputs {
        now,
        capture,
        exclusive_fullscreen,
        game_elevated: holder.is_some_and(|run| run.sighting.elevated),
        encoder_failure: encoder_failure.as_deref(),
        codec_fallback: live.and_then(|l| l.encoder_health().fallback()),
        regions_off: live.and_then(|l| l.encoder_health().regions_off()),
        full_chroma_off: live.and_then(|l| l.encoder_health().chroma_block()),
        lost_audio: &lost_audio,
        game_audio_whole_system: audio.is_some_and(AudioTracks::game_whole_system),
        disk_low: control.disk_low,
        buffer_lost: live.map(|l| l.ring().given_up()).filter(|lost| *lost > TimeSpan::ZERO),
        gsi_port_in_use: control.gsi.port_in_use(),
        silent_integration: silent_integration.as_ref(),
    };
    control.health.update(&inputs)
}

/// Rebuilds the holder's capture session when its rebuild is due (module doc, Health and
/// status).
fn rebuild_capture(control: &mut Control, now: Timestamp) {
    let Some(at) = control.holder() else { return };
    let Some(live) = control.runs[at].live.as_mut() else { return };
    if !control.health.rebuild_due(now) {
        return;
    }
    // The capture's issue comes first (`crate::health`).
    let issue = control.health.issues().first();
    let Some(capture) = live.running_capture() else {
        tracing::warn!("the capture could not be rebuilt ({issue:?}): no capture runs");
        return;
    };
    match capture.rebuild() {
        Ok(_) => {
            tracing::info!("the capture was rebuilt ({issue:?})");
            crate::frame::encode::seam::capture_rebuilt();
        }
        Err(error) => tracing::warn!("the capture could not be rebuilt ({issue:?}): {error}"),
    }
}

/// Rebuilds the holder's capture session when its window stands still at a new size (module doc,
/// Health and status).
fn settle_capture(control: &mut Control, now: Timestamp) {
    let live = control.holder().and_then(|at| control.runs[at].live.as_mut());
    match live.and_then(Live::running_capture).map(|capture| capture.settle(now)) {
        None | Some(Ok(None)) => {}
        Some(Ok(Some(size))) => {
            tracing::info!("the capture was rebuilt for a window that stands still at {size}");
            crate::frame::encode::seam::capture_rebuilt();
        }
        Some(Err(error)) => tracing::warn!("the capture could not follow a new size: {error}"),
    }
}

/// Rebuilds the holder's capture session when the colour watch says its display's colour may
/// have changed and it did (module doc, Display colour); a parked one is read at its resume.
fn follow_colour(control: &mut Control) {
    let holder = control.holder().map(|at| &mut control.runs[at]);
    let monitor = holder.as_ref().map(|run| run.sighting.monitor);
    let capture = holder.and_then(|run| run.live.as_mut()).and_then(Live::running_capture);
    let due = control.colour.due(capture.as_ref().and(monitor));
    if let Some(reason) = due.no_events {
        tracing::warn!("{reason}; a display's colour change applies at the capture's next resume");
    }
    let Some(capture) = capture.filter(|_| due.read) else { return };
    match capture.follow_colour() {
        Ok(None) => {}
        Ok(Some(setup)) => tracing::info!("the display's colour mode changed: {:?}", setup.format),
        Err(error) => tracing::warn!("the capture could not follow its display's colour: {error}"),
    }
}

/// The free space of the clips volume against the ring budgets (module doc, Disk space).
fn check_disk(control: &mut Control) {
    let budget = |settings: &Settings| config::ring_budget(&settings.recording, &settings.audio);
    let budgets = if control.runs.is_empty() {
        let Some(sent) = control.sent.as_ref() else { return };
        budget(sent)
    } else {
        let sum = control.runs.iter().map(|run| budget(&run.settings).as_bytes()).sum();
        ByteSize::from_bytes(sum)
    };
    let threshold = config::disk_low_threshold(budgets);
    let clips = control.paths.clips_dir();
    // The clips folder may not exist yet; its volume is that of its nearest existing parent.
    let Some(dir) = clips.ancestors().find(|dir| dir.is_dir()) else { return };
    control.disk_low = match platform::free_space(dir) {
        Ok(free) => (free < threshold).then_some(free),
        Err(error) => {
            tracing::warn!("the free space of {} is unknown: {error}", dir.display());
            None
        }
    };
}

/// Writes the status for `status()`: the holder's state, process and counters, and every run in
/// `running`, the holder's first. `StatusChanged` when the state, the game's process or the
/// running games changed, or `changed`. A new process of the same game is no state change, but
/// the recorder's game hotkeys follow that process (`PipelineStatus::game_pid`), and the tray's
/// tooltip names the running games, so both are published at once.
pub(super) fn publish_status(control: &mut Control, now: Timestamp, changed: bool) {
    let holder = control.holder();
    let state =
        holder.map_or(RecorderState::WaitingForGame, |at| control.runs[at].session.state(now));
    let live = holder.and_then(|at| control.runs[at].live.as_mut());
    let outer = live.map(|live| live.publish(&control.counters)).unwrap_or_default();
    let game_pid = holder.map(|at| control.runs[at].sighting.pid);
    let others = (0..control.runs.len()).filter(|at| Some(*at) != holder);
    let running: Vec<RunningGame> = holder
        .into_iter()
        .chain(others)
        .map(|at| {
            let run = &control.runs[at];
            RunningGame {
                game: run.game().clone(),
                pid: run.sighting.pid,
                buffering: run.session.buffering() && run.live.is_some(),
                parked: Some(at) != holder,
            }
        })
        .collect();
    let mut shared =
        control.shared.status.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let pid_changed = shared.game_pid != game_pid;
    let running_changed = shared.running != running;
    *shared = PipelineStatus {
        state: state.clone(),
        stats: control.counters.snapshot(outer),
        health: control.health.issues().to_vec(),
        switched_off: control.switched_off.clone(),
        game_pid,
        running,
        is_recording_lent: control.addons.is_recording(),
    };
    drop(shared);
    #[cfg(test)]
    control.shared.published.notify_all();
    let state_changed = without_elapsed(&state) != without_elapsed(&control.state);
    control.state = state;
    if changed || state_changed || pid_changed || running_changed {
        (control.sink)(PipelineEvent::StatusChanged);
    }
    integrations::publish(control, now);
}

/// The state with a recording's elapsed time zeroed, so its passing is no change.
fn without_elapsed(state: &RecorderState) -> RecorderState {
    match state {
        RecorderState::Recording { game, id, buffering, .. } => RecorderState::Recording {
            game: game.clone(),
            id: *id,
            buffering: *buffering,
            elapsed: TimeSpan::ZERO,
        },
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::game::GameId;
    use bsp_model::ids::RecordingId;

    use super::*;

    #[test]
    fn a_recordings_elapsed_time_is_no_state_change() {
        let game = GameId::new("cs2");
        let at = |secs| RecorderState::Recording {
            game: game.clone(),
            id: RecordingId(1),
            buffering: true,
            elapsed: TimeSpan::from_secs(secs),
        };
        assert_eq!(without_elapsed(&at(1)), without_elapsed(&at(9)));
        let other = RecorderState::Recording {
            game: game.clone(),
            id: RecordingId(1),
            buffering: false,
            elapsed: TimeSpan::ZERO,
        };
        assert_ne!(without_elapsed(&at(1)), other);
    }

    #[test]
    fn a_retarget_names_what_changed_and_a_sighting_without_one_keeps_the_capture() {
        let old = GameSighting {
            game: GameId::new("the-finals"),
            pid: 7,
            hwnd: 0x10,
            monitor: 0x100,
            elevated: false,
            detected: None,
        };
        let new_window = GameSighting { hwnd: 0x20, ..old.clone() };
        let restarted = GameSighting { pid: 8, hwnd: 0x30, ..old.clone() };
        let moved = GameSighting { monitor: 0x200, ..old.clone() };
        let elevated = GameSighting { elevated: true, ..old.clone() };
        let cases = [
            ("new window", &new_window, false, Some("window 0x10 -> 0x20 (pid 7)")),
            ("new process", &restarted, false, Some("process 7 -> 8, window 0x10 -> 0x30")),
            ("monitor, window capture", &moved, false, None),
            ("monitor, monitor capture", &moved, true, Some("monitor 0x100 -> 0x200 (pid 7)")),
            ("elevation", &elevated, true, None),
        ];
        for (name, new, monitor_capture, expected) in cases {
            assert_eq!(target_change(&old, new, monitor_capture).as_deref(), expected, "{name}");
        }
    }
}
