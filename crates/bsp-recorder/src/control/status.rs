//! What the apps and the tray see of the recorder, and when they see it ([`Report`]).
//!
//! The status is the pipeline's, merged with what only the recorder knows: hotkeys another
//! program owns and a pipeline that did not start. It goes to every app on each
//! `StatusChanged` and, while a game runs, once per [`STATUS_INTERVAL`]; while no game runs
//! nothing is scheduled, so the control thread sleeps until a message comes ([`next_wait`]).
//! The tray gets a new view only when it changed, and `EcoQoS` is switched only on a change
//! between "no game" and "a game". The window thread gets the game's process only when it
//! changed: its game hotkeys follow that process. It gets what the session records of
//! the input only when that changed. The status is the holder's; its list of every
//! running game goes to the apps with it and into the tray's tooltip.

use std::time::Duration;

use bsp_input::Capture;
use bsp_ipc::Notice;
use bsp_model::control::PipelineStatus;
use bsp_model::game::DetectedGame;
use bsp_model::settings::{HotkeyAction, Settings};
use bsp_model::stats::{HealthIssue, RecorderState};
use bsp_model::time::{TimeSpan, Timestamp};

use super::VERSION;
use crate::hotkeys::taken_issues;
use crate::tray::TrayView;

/// How often the status goes to the apps while a game runs.
pub const STATUS_INTERVAL: TimeSpan = TimeSpan::from_secs(1);

/// How long the control thread may sleep: without limit while no status broadcast is due (no
/// game runs), else until it is due.
pub fn next_wait(next_status: Option<Timestamp>, now: Timestamp) -> Option<Duration> {
    let due = next_status?;
    let hns = u64::try_from(due.since(now).as_hns()).unwrap_or(0);
    Some(Duration::from_nanos(hns.saturating_mul(100)))
}

/// The status broadcast interval for a state: none while no game runs.
pub fn status_interval(state: &RecorderState) -> Option<TimeSpan> {
    match state {
        RecorderState::WaitingForGame => None,
        RecorderState::Idle { .. }
        | RecorderState::Buffering { .. }
        | RecorderState::Recording { .. } => Some(STATUS_INTERVAL),
    }
}

/// The last status, what the recorder adds to it, and what the desktop last got.
#[derive(Default)]
pub(super) struct Report {
    status: PipelineStatus,
    /// Why the last pipeline start failed.
    pub(super) failure: Option<String>,
    /// Why the pipeline does not run while the user is away (submodule `presence`).
    pub(super) paused: Option<&'static str>,
    /// The bindings the window thread could not bind.
    pub(super) taken: Vec<HotkeyAction>,
    shown: Option<TrayView>,
    efficiency: Option<bool>,
    /// The game's process the window thread last got.
    game: Option<GamePid>,
    /// What the window thread last got as the session's recorded input.
    input: Option<Capture>,
    next_status: Option<Timestamp>,
}

/// The process of the game the pipeline runs for (`PipelineStatus::game_pid`), `None` while no
/// game runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GamePid(pub(super) Option<u32>);

/// What a refresh changed: the new `EcoQoS` state, the new tray view and the new process of the
/// running game, if any.
pub(super) struct Changes<'a> {
    pub(super) efficiency: Option<bool>,
    pub(super) tray: Option<&'a TrayView>,
    pub(super) game: Option<GamePid>,
}

impl Report {
    /// Takes the pipeline's `status` (`None` while it does not run) and works out what the
    /// desktop must change; schedules the next broadcast while a game runs. `detected` names
    /// the detected games in the tray.
    pub(super) fn refresh(
        &mut self,
        status: Option<PipelineStatus>,
        settings: &Settings,
        detected: &[DetectedGame],
        now: Timestamp,
    ) -> Changes<'_> {
        if let Some(status) = status {
            self.status = status;
        }
        let idle = self.status.state == RecorderState::WaitingForGame;
        let efficiency = (self.efficiency != Some(idle)).then_some(idle);
        self.efficiency = Some(idle);
        let pid = GamePid(self.status.game_pid);
        let game = (self.game != Some(pid)).then_some(pid);
        self.game = Some(pid);
        self.next_status = status_interval(&self.status.state)
            .map(|interval| self.next_status.unwrap_or(now + interval));
        let failure = self.failure.as_deref();
        let view = TrayView::new(&self.status, &self.health(), failure, settings, detected);
        let tray = if self.shown.as_ref() == Some(&view) {
            None
        } else {
            self.shown = Some(view);
            self.shown.as_ref()
        };
        Changes { efficiency, tray, game }
    }

    /// `wanted` when the window thread has not got it yet as the session's recorded input.
    pub(super) fn input_change(&mut self, wanted: Capture) -> Option<Capture> {
        let changed = self.input != Some(wanted);
        self.input = Some(wanted);
        changed.then_some(wanted)
    }

    /// The pipeline's last state.
    pub(super) fn state(&self) -> &RecorderState {
        &self.status.state
    }

    /// Forgets the pipeline's last status once it shut down for the user's absence, so the
    /// tray and the apps show no game until it runs again.
    pub(super) fn clear_status(&mut self) {
        self.status = PipelineStatus::default();
    }

    /// How long the control thread may sleep at `now` ([`next_wait`]).
    pub(super) fn wait(&self, now: Timestamp) -> Option<Duration> {
        next_wait(self.next_status, now)
    }

    /// Whether the scheduled broadcast is due at `now`; a due one is taken off the schedule.
    pub(super) fn take_due(&mut self, now: Timestamp) -> bool {
        let due = self.next_status.is_some_and(|due| now >= due);
        if due {
            self.next_status = None;
        }
        due
    }

    pub(super) fn notice(&self) -> Notice {
        Notice::Status {
            state: self.status.state.clone(),
            stats: self.status.stats,
            health: self.health(),
            version: VERSION.to_owned(),
            running: self.status.running.clone(),
            switched_off: self.status.switched_off.clone(),
        }
    }

    /// The reason every recording command answers with while the pipeline does not run.
    pub(super) fn not_running(&self) -> String {
        if let Some(paused) = self.paused {
            return format!("Recording is paused while {paused}");
        }
        let reason = self.failure.as_deref().unwrap_or("unknown reason");
        format!("The recording pipeline did not start: {reason}")
    }

    /// The pipeline's issues plus the recorder's own.
    fn health(&self) -> Vec<HealthIssue> {
        let mut health = self.status.health.clone();
        if self.failure.is_some() {
            health.push(HealthIssue::EncoderFailed { detail: self.not_running() });
        }
        for issue in taken_issues(&self.taken) {
            if !health.contains(&issue) {
                health.push(issue);
            }
        }
        health
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::control::RunningGame;
    use bsp_model::game::GameId;

    use super::*;

    #[test]
    fn the_idle_loop_waits_without_a_timer_and_a_running_game_wakes_it_each_second() {
        assert_eq!(status_interval(&RecorderState::WaitingForGame), None);
        let game = GameId::new("cs2");
        for state in [
            RecorderState::Idle { game: game.clone() },
            RecorderState::Buffering { game: game.clone() },
            RecorderState::Recording { game, buffering: false, elapsed: TimeSpan::ZERO },
        ] {
            assert_eq!(status_interval(&state), Some(TimeSpan::from_secs(1)), "{state:?}");
        }
        let now = Timestamp::from_hns(50_000_000);
        assert_eq!(next_wait(None, now), None, "no game: wait for a message only");
        let due = now + TimeSpan::from_millis(400);
        assert_eq!(next_wait(Some(due), now), Some(Duration::from_millis(400)));
        assert_eq!(next_wait(Some(now - TimeSpan::from_secs(1)), now), Some(Duration::ZERO));
    }

    #[test]
    fn a_report_schedules_only_while_a_game_runs_and_changes_the_desktop_only_on_a_change() {
        let settings = Settings::default();
        let now = Timestamp::from_hns(10_000_000);
        let mut report = Report::default();
        let first = report.refresh(None, &settings, &[], now);
        assert_eq!(first.efficiency, Some(true), "no game: EcoQoS on");
        assert!(first.tray.is_some());
        assert_eq!(first.game, Some(GamePid(None)), "the window thread learns that no game runs");
        assert_eq!(report.wait(now), None);
        let again = report.refresh(None, &settings, &[], now);
        assert!(again.efficiency.is_none() && again.tray.is_none(), "nothing changed");
        assert_eq!(again.game, None);
        let game = PipelineStatus {
            state: RecorderState::Buffering { game: GameId::new("cs2") },
            game_pid: Some(40),
            ..PipelineStatus::default()
        };
        let started = report.refresh(Some(game.clone()), &settings, &[], now);
        assert_eq!(started.efficiency, Some(false));
        assert_eq!(started.game, Some(GamePid(Some(40))), "the game hotkeys follow its process");
        assert_eq!(report.wait(now), Some(Duration::from_secs(1)));
        let later = now + TimeSpan::from_millis(300);
        let unchanged = report.refresh(Some(game), &settings, &[], later);
        assert_eq!(unchanged.game, None, "the same process again");
        assert_eq!(report.wait(later), Some(Duration::from_millis(700)), "the schedule holds");
        assert!(!report.take_due(later));
        assert!(report.take_due(now + STATUS_INTERVAL));
        assert_eq!(report.wait(now + STATUS_INTERVAL), None, "taken off until the next refresh");
    }

    /// A second game beside the holder changes the tray's tooltip and goes to the apps
    /// in the status notice; the game hotkeys stay on the holder's process.
    #[test]
    fn a_second_running_game_reaches_the_tray_and_the_notice_and_leaves_the_hotkeys() {
        let settings = Settings::default();
        let now = Timestamp::from_hns(10_000_000);
        let run = |game: &str, pid: u32, parked: bool| RunningGame {
            game: GameId::new(game),
            pid,
            buffering: true,
            parked,
        };
        let alone = PipelineStatus {
            state: RecorderState::Buffering { game: GameId::new("cs2") },
            game_pid: Some(40),
            running: vec![run("cs2", 40, false)],
            ..PipelineStatus::default()
        };
        let mut report = Report::default();
        let _first = report.refresh(Some(alone.clone()), &settings, &[], now);
        let mut both = alone;
        both.running.push(run("the-finals", 41, true));
        let changes = report.refresh(Some(both.clone()), &settings, &[], now);
        assert_eq!(changes.game, None, "the hotkeys stay on the holder's process");
        let tooltip = &changes.tray.expect("a new tooltip").tooltip;
        assert!(tooltip.ends_with("\nAlso running: THE FINALS"), "{tooltip}");
        let Notice::Status { running, .. } = report.notice() else { panic!("a status") };
        assert_eq!(running, both.running);
    }

    /// The apps learn which switched-off game runs, so the quick settings can offer to record it.
    #[test]
    fn the_status_names_the_switched_off_game_the_pipeline_sees() {
        let settings = Settings::default();
        let now = Timestamp::from_hns(10_000_000);
        let mut report = Report::default();
        let _none = report.refresh(Some(PipelineStatus::default()), &settings, &[], now);
        let Notice::Status { switched_off, .. } = report.notice() else { panic!("a status") };
        assert_eq!(switched_off, None);
        let seen =
            PipelineStatus { switched_off: Some(GameId::new("larp")), ..PipelineStatus::default() };
        let _seen = report.refresh(Some(seen), &settings, &[], now);
        let Notice::Status { switched_off, .. } = report.notice() else { panic!("a status") };
        assert_eq!(switched_off, Some(GameId::new("larp")));
    }
}
