//! Records whole matches, or everything from a game's start to its end.

use std::collections::BTreeMap;

use backspin::contract::message::RunId;
use backspin::prelude::*;
use backspin::recorder::Recording;
use kit_matches::{MatchEnded, MatchStarted};

#[derive(Default)]
struct RecordMatches {
    /// The runs of games it shall record now. A recording goes on as long as this holds it; there
    /// is none before the recorder has begun, or while the user records.
    wanted: State<BTreeMap<RunId, Option<Recording>>>,
}

#[derive(Settings)]
struct Prefs {
    /// Record
    /// Long recordings take several GB an hour. Your own recording always goes first.
    #[setting(per_game, default = What::Matches)]
    what: What,
}

#[derive(Choices, Clone, Copy, PartialEq)]
enum What {
    /// Whole matches
    /// In games that tell when a match begins.
    Matches,
    /// The whole game
    /// From its start until you close it.
    Game,
    /// Nothing
    Nothing,
}

impl Addon for RecordMatches {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.on(Self::match_started);
        app.on(Self::match_ended);
        app.on(Self::game_started);
        app.on(Self::game_ended);
        app.works_in_background();
        app.may(Permission::Record, "to start and stop a recording with your match");
    }
}

/// What the user wants of this game.
fn wanted(game: &str) -> What {
    settings_for::<Prefs>(game).what
}

impl RecordMatches {
    async fn match_started(&self, own: MatchStarted) -> Result {
        if wanted(&own.game) == What::Matches {
            let Some(run) = app::run_of(&own.game) else { return Ok(()) };
            self.record(&run, "Whole match").await?;
        }
        Ok(())
    }

    fn match_ended(&self, own: MatchEnded) {
        // A recording of the whole game goes on over all its matches.
        if wanted(&own.game) != What::Game {
            // Without a run the game has closed, and that has stopped it.
            if let Some(run) = app::run_of(&own.game) {
                self.stop(&run);
            }
        }
    }

    async fn game_started(&self, GameStarted(run): GameStarted) -> Result {
        if wanted(&run.game) == What::Game {
            self.record(&run, &run.game_name).await?;
        }
        Ok(())
    }

    /// Also for a match that never said it was over.
    fn game_ended(&self, GameEnded(run): GameEnded) {
        self.stop(&run);
    }

    async fn record(&self, run: &GameRun, title: &str) -> Result {
        self.wanted.update(|wanted| drop(wanted.insert(run.id, None)));
        match recorder::record(run, title).await {
            Ok(recording) => self.wanted.update(|wanted| {
                // The match can be over before the recorder has begun; then this ends it.
                if let Some(own) = wanted.get_mut(&run.id) {
                    *own = Some(recording);
                }
            }),
            // The user records already, and that one stays theirs.
            Err(error) if error.kind() == Some(FaultKind::Busy) => info(error.text()),
            Err(error) => return Err(error),
        }
        Ok(())
    }

    fn stop(&self, run: &GameRun) {
        self.wanted.update(|wanted| drop(wanted.remove(&run.id)));
    }
}

backspin::export!(RecordMatches);

#[cfg(test)]
mod tests {
    use backspin::contract::op::{Op, RecorderOp};
    use backspin::test::TestApp;
    use kit_matches::Match;

    use super::*;

    fn match_starts(app: &mut TestApp<RecordMatches>) {
        app.event(&MatchStarted { game: "cs2".into(), of: Match::default() });
    }

    fn match_ends(app: &mut TestApp<RecordMatches>) {
        app.event(&MatchEnded { game: "cs2".into(), of: Match::default() });
    }

    fn is_recording(op: &Op) -> bool {
        matches!(op, Op::Recorder(RecorderOp::Record { .. }))
    }

    /// Whether it records in the game's menu, in a match, and after the match.
    fn evening(what: What) -> [bool; 3] {
        let mut app = TestApp::<RecordMatches>::new();
        app.settings(&Prefs { what });
        app.game_starts("cs2");
        let in_menu = app.holds(is_recording);
        match_starts(&mut app);
        let in_match = app.holds(is_recording);
        match_ends(&mut app);
        let after = app.holds(is_recording);
        app.game_ends("cs2");
        assert!(!app.holds(is_recording), "nothing goes on after the game");
        [in_menu, in_match, after]
    }

    #[test]
    fn it_records_what_the_user_picked() {
        assert_eq!(evening(What::Matches), [false, true, false]);
        assert_eq!(evening(What::Game), [true, true, true]);
        assert_eq!(evening(What::Nothing), [false, false, false]);
    }

    #[test]
    fn a_game_that_closes_in_a_match_ends_the_recording() {
        let mut app = TestApp::<RecordMatches>::new();
        app.game_starts("cs2");
        match_starts(&mut app);
        app.game_ends("cs2");
        assert!(!app.holds(is_recording));
    }

    #[test]
    fn another_game_leaves_the_recording_alone() {
        let mut app = TestApp::<RecordMatches>::new();
        app.game_starts("cs2");
        match_starts(&mut app);
        app.game_starts("tetris");
        app.game_ends("tetris");
        assert!(app.holds(is_recording));
    }

    #[test]
    fn the_users_own_recording_goes_first_without_a_word() {
        let mut app = TestApp::<RecordMatches>::new();
        app.refuses(is_recording, FaultKind::Busy, "You are recording");
        app.game_starts("cs2");
        match_starts(&mut app);
        assert!(!app.holds(is_recording));
        assert_eq!(app.failed(), [""; 0]);
    }

    #[test]
    fn a_recording_the_user_stopped_stays_stopped_until_the_next_match() {
        let mut app = TestApp::<RecordMatches>::new();
        app.game_starts("cs2");
        match_starts(&mut app);
        app.ends(is_recording);
        match_ends(&mut app);
        assert_eq!(app.did().iter().filter(|op| is_recording(op)).count(), 1);
        match_starts(&mut app);
        assert!(app.holds(is_recording));
    }
}
