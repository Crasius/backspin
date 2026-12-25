//! Records whole matches: when one starts the recorder is told to record, and to stop when it is
//! over. The recorder knows one command for both, so nothing is sent without its own word on
//! whether it records ([`Whole::hear`]), and a recording the user started or stopped by hand is
//! left as it is.

use bsp_ipc::{ClientEvent, Command, IpcClient, Notice};
use bsp_model::stats::RecorderState;

/// The games whose matches are recorded.
const GAMES: [&str; 2] = ["league-of-legends", "cs2"];

/// Whose the running recording is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    None,
    /// The recorder was told to start and has not said yet that it did.
    Asked,
    Ours,
    /// The user's own, or one they stopped: this match is left alone.
    Theirs,
}

/// What the recorder's pipe said.
pub enum Heard {
    State(RecorderState),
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
                ClientEvent::Notice(Notice::Status { state, .. }) => on(Heard::State(state)),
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

    /// Takes what the pipe said, and tells the recorder to start or to stop when it is time.
    pub fn hear(&mut self, heard: &Heard) {
        let Heard::State(state) = heard else {
            (self.client, self.phase) = (None, Phase::None);
            return;
        };
        if self.step(state) {
            tracing::info!("Whole match: the recorder is told to start or stop recording.");
            self.send(&Command::ToggleRecording);
        }
        if !self.is_wanted && self.phase == Phase::None {
            self.client = None;
        }
    }

    /// Goes on by the recorder's `state`; whether to send the command.
    fn step(&mut self, state: &RecorderState) -> bool {
        let is_recording = matches!(state, RecorderState::Recording { .. });
        let is_game = state.game().is_some_and(|game| GAMES.contains(&game.as_str()));
        let (phase, is_told) = match (self.phase, self.is_wanted, is_recording) {
            (Phase::None, true, true) | (Phase::Ours, true, false) => (Phase::Theirs, false),
            (Phase::None, true, false) if is_game => (Phase::Asked, true),
            (Phase::Asked, true, true) => (Phase::Ours, false),
            (Phase::Asked | Phase::Ours, false, true) => (Phase::None, true),
            (_, false, _) => (Phase::None, false),
            (phase, true, _) => (phase, false),
        };
        self.phase = phase;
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
    use bsp_model::time::TimeSpan;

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

    /// Which of `states`, each with whether a match runs, sends the command.
    fn told(states: &[(bool, RecorderState)]) -> Vec<bool> {
        let mut whole = Whole::default();
        let step = |(is_wanted, state): &(bool, RecorderState)| {
            whole.is_wanted = *is_wanted;
            whole.step(state)
        };
        states.iter().map(step).collect()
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
        let status = Notice::Status {
            state: buffering("cs2"),
            stats: PipelineStats::default(),
            health: Vec::new(),
            version: String::new(),
            running: Vec::new(),
            switched_off: None,
        };
        server.send(client, &status).unwrap();
        whole.hear(&heard.recv_timeout(wait).unwrap());
        let (_, command) = commands.recv_timeout(wait).unwrap();
        assert!(matches!(command, Command::ToggleRecording), "{command:?}");
    }
}
