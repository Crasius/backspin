//! Records whole matches: when one starts the recorder is told to record, and to stop when it is
//! over. The recorder knows one command for both, so nothing is sent without its own fresh word on
//! whether it records ([`Whole::hear`]), and a recording the user started or stopped by hand is
//! left as it is.
//!
//! What the one command leaves open: a user's key press in the moment between the recorder's word
//! and the command ([`FRESH`] at most) is turned around by it.

use bsp_ipc::{ClientEvent, Command, IpcClient, Notice};
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};

/// The games whose matches are recorded.
const GAMES: [&str; 2] = ["league-of-legends", "cs2"];
/// How old the recorder's word may be to act on it; an older one is asked for again (our own).
const FRESH: TimeSpan = TimeSpan::from_millis(500);
/// How long after the command, or after the game is back from a locked session, a recording that
/// starts counts as the add-on's (our own; the recorder starts one within a second or two).
const STARTS: TimeSpan = TimeSpan::from_secs(10);

/// Whose the running recording is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    None,
    /// The recorder was told to start then, and has not said yet that it did.
    Asked(Timestamp),
    Ours,
    /// Ours, cut while the session is locked: the recorder starts it again by itself once the
    /// game is back, which it is since then.
    Away(Option<Timestamp>),
    /// The recorder was told to stop ours, and has not said yet that it did.
    Stopping,
    /// The user's own, or one they stopped: this match is left alone.
    Theirs,
}

/// What the recorder's pipe said, and when.
pub enum Heard {
    State(RecorderState, Timestamp),
    /// A command was refused, this client's or another's.
    Refused,
    Lost,
}

#[derive(Default)]
pub struct Whole {
    client: Option<IpcClient>,
    phase: Phase,
    is_wanted: bool,
}

impl Whole {
    /// A match that shall be recorded runs, or none does. Connects to the recorder's pipe `pipe`
    /// when there is something to ask; `on` hears what it says, on a thread of its own.
    pub fn want(&mut self, is_wanted: bool, pipe: &str, on: impl Fn(Heard) + Send + 'static) {
        if self.is_wanted == is_wanted && (self.client.is_some() || !is_wanted) {
            return;
        }
        self.is_wanted = is_wanted;
        if self.client.is_none() && is_wanted {
            let connected = IpcClient::connect(pipe, move |event| match event {
                ClientEvent::Notice(Notice::Status { state, .. }) => {
                    on(Heard::State(state, QpcClock.now()));
                }
                ClientEvent::Notice(Notice::CommandFailed { .. }) => on(Heard::Refused),
                ClientEvent::Notice(_) => {}
                ClientEvent::Disconnected(_) => on(Heard::Lost),
            });
            match connected {
                Ok(client) => self.client = Some(client),
                Err(error) => tracing::info!("The recorder is not reachable: {error}"),
            }
        }
        self.send(&Command::QueryStatus);
    }

    /// Whether a recording of the add-on may still run.
    pub fn is_busy(&self) -> bool {
        self.client.is_some() && !matches!(self.phase, Phase::None | Phase::Theirs)
    }

    /// Takes what the pipe said, and tells the recorder to start or to stop when it is time.
    pub fn hear(&mut self, heard: &Heard) {
        let (state, at) = match heard {
            Heard::State(state, at) => (state, *at),
            Heard::Refused => {
                // It does not say whose command: the next state tells whether ours was done.
                self.send(&Command::QueryStatus);
                return;
            }
            Heard::Lost => {
                (self.client, self.phase) = (None, Phase::None);
                return;
            }
        };
        if QpcClock.now() - at > FRESH {
            self.send(&Command::QueryStatus);
            return;
        }
        if self.step(state, at) {
            tracing::info!("Whole match: the recorder is told to start or stop recording.");
            self.send(&Command::ToggleRecording);
        }
        if !self.is_wanted && self.phase == Phase::None {
            self.client = None;
        }
    }

    /// Goes on by the recorder's `state` at `now`; whether to send the command.
    fn step(&mut self, state: &RecorderState, now: Timestamp) -> bool {
        let is_recording = matches!(state, RecorderState::Recording { .. });
        let is_game = state.game().is_some_and(|game| GAMES.contains(&game.as_str()));
        let is_soon = |since: Timestamp| now - since <= STARTS;
        let is_wanted = self.is_wanted;
        let (phase, is_told) = match (self.phase, is_recording) {
            // Not before it has stopped is the client let go or a new match begun.
            (Phase::Stopping, true) => (Phase::Stopping, false),
            (Phase::Stopping, false) if !is_wanted => (Phase::None, false),
            (Phase::None | Phase::Stopping, false) if is_wanted && is_game => {
                (Phase::Asked(now), true)
            }
            (Phase::Ours, false) if is_wanted && state.game().is_none() => {
                (Phase::Away(None), false)
            }
            // The user's own runs, or they stopped ours.
            (Phase::None, true) | (Phase::Ours, false) if is_wanted => (Phase::Theirs, false),
            (Phase::Asked(since) | Phase::Away(Some(since)), true) if !is_soon(since) => {
                (Phase::Theirs, false)
            }
            (Phase::Asked(_) | Phase::Away(_) | Phase::Ours, true) if is_wanted => {
                (Phase::Ours, false)
            }
            (Phase::Asked(_) | Phase::Away(_) | Phase::Ours, true) => (Phase::Stopping, true),
            // Told to start a moment ago: it may do so yet, and is stopped then.
            (Phase::Asked(since), false) if is_wanted || is_soon(since) => {
                (Phase::Asked(since), false)
            }
            (Phase::Away(None), false) if is_wanted => {
                (Phase::Away(state.game().map(|_| now)), false)
            }
            (phase, _) if is_wanted => (phase, false),
            _ => (Phase::None, false),
        };
        self.phase = phase;
        // A match that ended leaves the user's own recording alone, and the next begins anew.
        if !is_wanted && self.phase == Phase::Theirs {
            self.phase = Phase::None;
        }
        is_told
    }

    fn send(&self, command: &Command) {
        if let Some(client) = &self.client
            && let Err(error) = client.send(command)
        {
            tracing::info!("The recorder did not take a command: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use bsp_ipc::IpcServer;
    use bsp_model::game::GameId;
    use bsp_model::stats::PipelineStats;

    use super::*;

    fn buffering(game: &str) -> RecorderState {
        RecorderState::Buffering { game: GameId::new(game) }
    }

    fn recording() -> RecorderState {
        RecorderState::Recording {
            game: GameId::new("cs2"),
            buffering: true,
            elapsed: TimeSpan::ZERO,
        }
    }

    /// Which of `states`, one a second, each with whether a match runs, sends the command.
    fn told(states: &[(bool, RecorderState)]) -> Vec<bool> {
        let timed: Vec<_> = (0..).zip(states).map(|(at, (on, state))| (at, *on, state)).collect();
        told_at(&timed)
    }

    /// [`told`] with the second each state is said at.
    fn told_at(states: &[(i64, bool, &RecorderState)]) -> Vec<bool> {
        let (mut whole, start) = (Whole::default(), QpcClock.now());
        let step = |(at, is_wanted, state): &(i64, bool, &RecorderState)| {
            whole.is_wanted = *is_wanted;
            whole.step(state, start + TimeSpan::from_secs(*at))
        };
        states.iter().map(step).collect()
    }

    #[test]
    fn a_start_that_failed_does_not_claim_the_users_later_recording() {
        let (idle, runs) = (buffering("cs2"), recording());
        let states = [(0, true, &idle), (60, true, &runs), (61, false, &runs)];
        assert_eq!(told_at(&states), [true, false, false]);
    }

    #[test]
    fn a_recording_the_lock_screen_cut_is_still_stopped_at_the_end() {
        let (idle, runs, away) = (buffering("cs2"), recording(), RecorderState::WaitingForGame);
        let back = [
            (0, true, &idle),
            (1, true, &runs),
            (60, true, &away),
            (300, true, &idle),
            (301, true, &runs),
            (900, false, &runs),
        ];
        assert_eq!(told_at(&back), [true, false, false, false, false, true]);
        let by_hand = [
            (0, true, &idle),
            (1, true, &runs),
            (60, true, &away),
            (300, true, &idle),
            (400, true, &runs),
            (900, false, &runs),
        ];
        assert_eq!(told_at(&by_hand), [true, false, false, false, false, false]);
    }

    #[test]
    fn a_stop_is_sent_once_and_the_next_match_waits_for_it() {
        let states = [
            (true, buffering("cs2")),
            (true, recording()),
            (false, recording()),
            (false, recording()),
            (true, recording()),
            (true, buffering("cs2")),
        ];
        assert_eq!(told(&states), [true, false, true, false, false, true]);
        let short = [(true, buffering("cs2")), (false, buffering("cs2")), (false, recording())];
        assert_eq!(told(&short), [true, false, true], "a match over before the recording ran");
    }

    #[test]
    fn a_match_is_recorded_from_its_start_to_its_end_with_one_command_each() {
        let states = [
            (true, buffering("cs2")),
            // The recorder repeats its state before it has started.
            (true, buffering("cs2")),
            (true, recording()),
            (true, recording()),
            (false, recording()),
            (false, buffering("cs2")),
        ];
        assert_eq!(told(&states), [true, false, false, false, true, false]);
    }

    #[test]
    fn what_the_user_records_or_stops_by_hand_is_left_alone() {
        let own = [(true, recording()), (true, recording()), (false, recording())];
        assert_eq!(told(&own), [false; 3], "the user's own recording goes on");
        let stopped = [
            (true, buffering("cs2")),
            (true, recording()),
            (true, buffering("cs2")),
            (true, buffering("cs2")),
            (false, buffering("cs2")),
            (true, buffering("cs2")),
        ];
        assert_eq!(told(&stopped), [true, false, false, false, false, true], "until the next");
        assert_eq!(told(&[(true, buffering("rust"))]), [false], "another game is in front");
        assert_eq!(told(&[(true, RecorderState::WaitingForGame)]), [false]);
    }

    #[test]
    fn the_recorder_hears_a_question_first_and_then_the_command() {
        let pipe = format!(r"\\.\pipe\Backspin.test-whole-{}", std::process::id());
        let (asked, commands) = mpsc::channel();
        let server = IpcServer::start(&pipe, move |client, command| {
            asked.send((client, command)).unwrap();
        });
        let server = server.unwrap();
        let (post, heard) = mpsc::channel();
        let mut whole = Whole::default();
        whole.want(true, &pipe, move |said| post.send(said).unwrap());
        let wait = Duration::from_secs(5);
        let (client, command) = commands.recv_timeout(wait).unwrap();
        assert!(matches!(command, Command::QueryStatus), "{command:?}");
        let status = |state| Notice::Status {
            state,
            stats: PipelineStats::default(),
            health: Vec::new(),
            version: String::new(),
            running: Vec::new(),
            switched_off: None,
        };
        let next = |whole: &mut Whole, said: &Notice| {
            server.send(client, said).unwrap();
            whole.hear(&heard.recv_timeout(wait).unwrap());
        };
        let is_toggle = || {
            let (_, command) = commands.recv_timeout(wait).unwrap();
            matches!(command, Command::ToggleRecording)
        };
        let old = QpcClock.now() - FRESH.mul(2);
        whole.hear(&Heard::State(buffering("cs2"), old));
        assert!(!is_toggle(), "an old word is asked for again");
        next(&mut whole, &status(buffering("cs2")));
        assert!(is_toggle());
        next(&mut whole, &status(recording()));
        whole.want(false, &pipe, |_| {});
        assert!(!is_toggle(), "a question first");
        next(&mut whole, &status(recording()));
        assert!(is_toggle(), "the stop arrives");
        assert!(whole.is_busy(), "until the recorder says so");
        next(&mut whole, &status(buffering("cs2")));
        assert!(!whole.is_busy() && whole.client.is_none());
    }
}
