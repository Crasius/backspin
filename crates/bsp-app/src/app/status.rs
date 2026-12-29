//! The recorder's state in the title row, in words: what the recorder does, how much the replay
//! buffer keeps, and for which game, by its real name ("THE FINALS, keeping the last 2:00", and
//! "THE FINALS, 2:00" where that has no room). The line and its dot are `ui_widgets::feedback::status_line`; this module says which words and which
//! dot. The dot breathes only while the buffer or a recording runs; a health issue turns it into
//! the warning ring, and a recorder that does not run, cannot be found or cannot be reached says so
//! in the line's error form ("Recorder not running"). Red stays for errors (rule `ui`, Direction).

use bsp_i18n::t;
use bsp_model::game::{GameCatalog, GameId};
use bsp_model::stats::RecorderState;
use ui_widgets::feedback::status_line::{Dot, StatusLine};
use ui_widgets::time_text;

use super::link::{LinkState, Status};

/// The line for the link's state and the recorder's last status; `games` names the game.
pub fn line(link: &LinkState, status: Option<&Status>, games: &GameCatalog) -> StatusLine {
    match (link, status) {
        (LinkState::Connected, Some(status)) => {
            let mut words = state_line(status, games);
            if !status.health.is_empty() {
                words.dot = Dot::Warning;
            }
            words
        }
        (LinkState::Connecting | LinkState::Connected, _) => {
            StatusLine::plain(t!("state.connecting"), Dot::Quiet)
        }
        (LinkState::Starting, _) => StatusLine::plain(t!("state.starting"), Dot::Quiet),
        (LinkState::Offline, _) => StatusLine::plain(t!("state.offline"), Dot::Error),
        (LinkState::Missing, _) => StatusLine::plain(t!("state.missing"), Dot::Error),
        (LinkState::Failed(_), _) => StatusLine::plain(t!("state.unavailable"), Dot::Error),
    }
}

fn state_line(status: &Status, games: &GameCatalog) -> StatusLine {
    let with_game = |game: &GameId, rest: String, dot: Dot| StatusLine {
        lead: games.name_of(game).to_owned(),
        rest: format!(", {rest}"),
        short: None,
        dot,
    };
    match &status.state {
        RecorderState::WaitingForGame => StatusLine::plain(t!("state.waiting"), Dot::Quiet),
        RecorderState::Idle { game } => with_game(game, t!("state.idle").to_owned(), Dot::Quiet),
        RecorderState::Buffering { game } => {
            let length = time_text::clock(status.buffer);
            let short = Some(format!("{}, {length}", games.name_of(game)));
            let rest = t!("state.keeping", length);
            StatusLine { short, ..with_game(game, rest, Dot::Live) }
        }
        RecorderState::Recording { game, elapsed, .. } => {
            let rest = t!("state.recording", time = time_text::clock(*elapsed));
            with_game(game, rest, Dot::Live)
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::game::GameId;
    use bsp_model::ids::RecordingId;
    use bsp_model::stats::{HealthIssue, RecorderState};
    use bsp_model::time::TimeSpan;
    use ui_widgets::feedback::status_line::Dot;

    use super::line;
    use crate::app::link::{LinkState, Status};

    fn status(state: RecorderState, health: Vec<HealthIssue>) -> Status {
        Status {
            state,
            buffer: TimeSpan::from_secs(90),
            health,
            version: "0.1.0".to_owned(),
            running: Vec::new(),
            switched_off: None,
        }
    }

    fn shown(link: &LinkState, status: Option<&Status>) -> (String, Dot) {
        let words = line(link, status, &bsp_games::catalog());
        (words.text(), words.dot)
    }

    #[test]
    fn the_line_names_the_game_what_the_recorder_keeps_and_its_dot() {
        let cs2 = || GameId::new("cs2");
        let cases = [
            (RecorderState::WaitingForGame, "Waiting for a game", Dot::Quiet),
            (
                RecorderState::Idle { game: cs2() },
                "Counter-Strike 2, replay buffer off",
                Dot::Quiet,
            ),
            (
                RecorderState::Buffering { game: cs2() },
                "Counter-Strike 2, keeping the last 1:30",
                Dot::Live,
            ),
            (
                RecorderState::Recording {
                    game: cs2(),
                    id: RecordingId(1),
                    buffering: true,
                    elapsed: TimeSpan::from_secs(3_725),
                },
                "Counter-Strike 2, recording 1:02:05",
                Dot::Live,
            ),
        ];
        for (state, text, dot) in cases {
            let status = status(state, Vec::new());
            assert_eq!(shown(&LinkState::Connected, Some(&status)), (text.to_owned(), dot));
        }
        let unknown = status(RecorderState::Idle { game: GameId::new("my-game") }, Vec::new());
        let (text, _) = shown(&LinkState::Connected, Some(&unknown));
        assert_eq!(text, "my-game, replay buffer off", "an unknown game shows its id");
    }

    #[test]
    fn a_health_issue_or_a_missing_recorder_changes_the_dot() {
        let issue = vec![HealthIssue::BlackCapture];
        let troubled = status(RecorderState::Buffering { game: GameId::new("cs2") }, issue);
        assert_eq!(shown(&LinkState::Connected, Some(&troubled)).1, Dot::Warning);
        let cases = [
            (LinkState::Connecting, Dot::Quiet),
            (LinkState::Connected, Dot::Quiet),
            (LinkState::Starting, Dot::Quiet),
            (LinkState::Offline, Dot::Error),
            (LinkState::Missing, Dot::Error),
            (LinkState::Failed("denied".into()), Dot::Error),
        ];
        for (link, dot) in cases {
            assert_eq!(shown(&link, None).1, dot, "{link:?}");
        }
    }
}
