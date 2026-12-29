//! The settings on the control thread: the ones the recorder sent, the ones each run runs on,
//! and what a change of them does to a running pipeline .
//!
//! - **Effective settings.** `Control::sent` holds the settings as the recorder sent them. Each
//!   run runs on its game's effective settings (`Run::settings`, `super::run`;
//!   `Settings::for_game`: its own recording and audio values where the user set them, the
//!   all-games values elsewhere), and everything on this thread reads a run's game through them:
//!   so a run starts, buffers, clips, drafts its sidecars and counts in the disk check on its
//!   game's settings, and whether the replay buffer starts with a game is that game's own choice.
//!   No value is shared between two runs. What belongs to no run (the push listener, the
//!   integrations' list, the disk check while no game runs) reads the sent ones.
//! - **A change** ([`take_sent`]) compares each run's effective settings before and after
//!   (`crate::config`, Changes). A change to another game's own values, or to all-games values a
//!   run's game does not follow, is none for that run. A value read at its next use changes
//!   nothing that runs; a live one goes into the running pipeline (`live::changes`), and a
//!   running recording hears of a new rate control; anything else, or a live step that failed,
//!   restarts the pipeline (`session`, Game seen): the replay buffer starts over and a running
//!   recording goes on in a new file. So does a rate control NVENC refused in its session, a
//!   bitrate above the AV1 level of the running stream ([`rate_refused`], from the next wake;
//!   `live::changes`, Rate control). Only the holder runs its stages: a parked run's buffer takes
//!   a live change in its ring at once and in its encoder at its resume, and a restart ends it,
//!   its pending clips first; its next hold of the capture starts it anew (`effects`, Release).
//! - **The hold** (`live::changes`, The hold). The ring step of a live change goes by the
//!   run's plan: the one that holds a match while its game's report asks for it, else the
//!   user's. A change that is none for the pipeline still makes the hold come or go, when the
//!   game's report or its auto clips were switched. The run's settings stay the user's.
//! - **The trigger policy** of a run is built for the auto-clip settings and its replay buffer's
//!   length, so it is replaced when either changes; its pending clips are cut first (`clips`,
//!   Pending auto clips), while the ring still holds the longer buffer. The policy has no way to
//!   take another span and keep them. The new policy is told the run's game at once and resolves
//!   that game's rule table from the new settings (`clips`, A run's game for its policy).
//! - **Disk space** is checked at once after every change (`ticks`, Disk space): the threshold
//!   follows the runs' ring budgets.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, TrySendError};

use bsp_i18n::Text;
use bsp_integration::{Game, GameAnswer, GameAsk, GameCode};
use bsp_model::settings::{HotkeyAction, Settings};
use bsp_model::time::Clock;
use bsp_policy::TriggerPolicy;

use crate::GameCodes;
use crate::clips::disk::DiskJob;
use crate::clock::SharedClock;
use crate::config::{self, LiveChange, Reaction};
use crate::platform;

use super::live::changes;
use super::session::Input;
use super::{
    Control, ControlMessage, GSI_RETRY_EVERY, clips, effects, log_tail, report, stats, ticks,
};

const BUFFER: Text = HotkeyAction::ToggleReplayBuffer.text();

/// New settings from the recorder (`super`, module doc).
pub(super) fn apply(control: &mut Control, new: &Settings) {
    let first = control.sent.is_none();
    control.paths = control.base_paths.clone().with_storage(&new.storage);
    if control.watcher.is_none() {
        let logs = control.base_paths.discovery_logs_dir();
        control.watcher = Some(control.scope.watcher(control.catalog.clone(), logs));
    }
    apply_gsi(control, new);
    take_sent(control, new);
    clips::follow_detector(control);
    clips::follow_polls(control);
    stats::follow(control);
    log_tail::follow(control);
    if first {
        start_up(control);
    }
    let now = control.clock.now();
    ticks::publish_status(control, now, false);
}

/// Makes `new` the sent settings; every run follows them (module doc, A change).
pub(super) fn take_sent(control: &mut Control, new: &Settings) {
    control.sent = Some(new.clone());
    control.next_disk = control.clock.now();
    for run in 0..control.runs.len() {
        let old = follow_game(control, run);
        react(control, run, &old);
    }
}

/// Puts the run at `run` on its game's effective settings of the sent ones (module doc,
/// Effective settings) and returns the ones before.
fn follow_game(control: &mut Control, run: usize) -> Settings {
    let Some(sent) = control.sent.as_ref() else { return control.runs[run].settings.clone() };
    let new = control.runs[run].effective(sent);
    let old = &control.runs[run].settings;
    let policy_changed = old.auto_clips != new.auto_clips
        || old.recording.replay_buffer != new.recording.replay_buffer;
    if policy_changed {
        clips::flush_policy(control, run);
        control.runs[run].policy = TriggerPolicy::new(&new.auto_clips, new.recording.replay_buffer);
        clips::name_game(control, run);
    }
    std::mem::replace(&mut control.runs[run].settings, new)
}

/// The sent settings as a test sets them: every run on them, without what a change of them does
/// and with the trigger policies the test made.
#[cfg(test)]
pub(super) fn set_sent(control: &mut Control, sent: Settings) {
    for run in &mut control.runs {
        run.settings = run.effective(&sent);
    }
    control.sent = Some(sent);
}

/// What the run at `run`'s pipeline does with its settings after `old` (module doc, A change).
fn react(control: &mut Control, run: usize, old: &Settings) {
    if control.runs[run].live.is_none() {
        return;
    }
    let new = &control.runs[run].settings;
    let change = match config::reaction(old, new) {
        // The hold may still come or go: the game's report was switched (module doc, The hold).
        Reaction::Keep => LiveChange::default(),
        Reaction::Live(change) => change,
        Reaction::Restart => {
            tracing::info!("the pipeline restarts on its game's new settings");
            return restart_pipeline(control, run);
        }
    };
    let now = control.clock.now();
    let plans = report::ring_plans(control, run);
    let live = control.runs[run].live.as_mut();
    let changed = live.map_or(Ok(()), |live| changes::apply_holding(live, &change, plans, now));
    match changed {
        Ok(()) if change == LiveChange::default() => {}
        Ok(()) => {
            tracing::info!("the running pipeline took its game's new settings");
            // The recording is the holder's: another run's change never touched it.
            if change.rate.is_some()
                && control.holder() == Some(run)
                && let Some((_, recording)) = control.recording.as_ref()
            {
                recording.rate_changed();
            }
        }
        Err(reason) => {
            tracing::warn!("the pipeline restarts on its new settings: {reason}");
            restart_pipeline(control, run);
        }
    }
}

/// The holder's encoder did not take the rate control of its settings: its pipeline restarts on
/// them (module doc, A change).
pub(super) fn rate_refused(control: &mut Control) {
    if let Some(holder) = control.holder()
        && control.runs[holder].session.pipeline_runs()
    {
        tracing::info!("the pipeline restarts for a rate control its encoder refused");
        restart_pipeline(control, holder);
    }
}

fn restart_pipeline(control: &mut Control, run: usize) {
    let game = control.runs[run].game().clone();
    let restart = Input::GameSeen { game, restart: true };
    if let Err(reason) = effects::apply_input(control, run, restart, BUFFER.get()) {
        control.fail(BUFFER.get(), reason);
    }
}

/// The first settings: recover a crashed recording and count today's auto clips.
fn start_up(control: &mut Control) {
    let job = DiskJob::Startup {
        paths: control.paths.clone(),
        local_now: control.local_now(),
        utc_offset_minutes: platform::utc_offset_minutes(),
    };
    if !control.disk.submit(job) {
        tracing::error!("the disk thread did not take the start-up scan");
    }
}

pub(super) fn apply_gsi(control: &mut Control, settings: &Settings) {
    let (sender, clock, codes) =
        (control.sender.clone(), control.clock.clone(), control.codes.clone());
    let sink = move || payloads(sender, clock, codes);
    let mut failures = Vec::new();
    let fail = |what: &str, reason| failures.push((what.to_owned(), reason));
    let now = control.clock.now();
    control.gsi.apply((&settings.integrations, now), &control.paths, sink, fail);
    for (what, reason) in failures {
        control.fail(&what, reason);
    }
    control.next_gsi_retry = now + GSI_RETRY_EVERY;
}

/// The listener's sink: each payload stamped on arrival, what the game's code says of it into the
/// control channel. Whether it is a payload of its game goes back to the game; one that came while
/// the code was gone counts as one, so the game goes on posting.
fn payloads(
    sender: SyncSender<ControlMessage>,
    clock: SharedClock,
    codes: GameCodes,
) -> impl FnMut(&'static Game, &str) -> bool + Send + 'static {
    let mut asked: BTreeMap<&'static str, Arc<dyn GameCode>> = BTreeMap::new();
    let mut gone = None;
    move |game, body| {
        let at = clock.now();
        let code = asked.entry(game.id).or_insert_with(|| codes(game));
        let label = || crate::gsi::label(game);
        let said = match code.ask(GameAsk::Push { body: body.to_owned(), at }) {
            GameAnswer::Said(said) => said,
            GameAnswer::Gone(why) => {
                if gone.as_ref() != Some(&why) {
                    tracing::warn!("{}: a payload was not read: {why}", label());
                    gone = Some(why);
                }
                return true;
            }
            _ => return false,
        };
        gone = None;
        let message = ControlMessage::Gsi(game.game_id(), Box::new(said), at);
        if let Err(TrySendError::Full(_)) = sender.try_send(message) {
            tracing::warn!("the control thread is behind; a payload was dropped: {}", label());
        }
        true
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
