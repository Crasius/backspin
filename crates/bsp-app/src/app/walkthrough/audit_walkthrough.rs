//! The clip audit (UT-02) of the shell at its worst: a game with a very long name in the title
//! row's state and on the cards, two health issues in the notice, on Clips, Games and Recording,
//! at every window size and scale the audit knows.

use bsp_model::game::{DetectedGame, Discovery, GameId};
use bsp_model::stats::{HealthIssue, RecorderState};
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use super::clips::NOW_MS;
use super::{Clip, World};
use crate::app::nav::{Page, Section};

const GAME: &str = "long-game";
const NAME: &str =
    "The Extraordinarily Long Chronicles of a Game Whose Name Never Ends: Definitive Edition";

#[test]
fn the_shell_holds_long_words_at_every_size() {
    let world = World::new("audit");
    world.recorder.set_detected(vec![DetectedGame {
        id: GameId::new(GAME),
        name: NAME.to_owned(),
        found: Discovery::Evidence,
        executables: vec!["longgame.exe".to_owned()],
        first_seen: WallTime::from_unix_millis(NOW_MS),
        last_seen: WallTime::from_unix_millis(NOW_MS),
        record: true,
        judged: true,
        misses: 0,
    }]);
    let clips: Vec<Clip> = (1..=8).map(|id| Clip::new(id).of(GAME, NAME)).collect();
    world.write_clips(&clips);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    let issues = vec![
        HealthIssue::AudioDeviceLost {
            track: "Microphone (Realtek High Definition Audio)".to_owned(),
        },
        HealthIssue::DiskLow { free: ByteSize::from_gib(2) },
    ];
    let buffering = RecorderState::Buffering { game: GameId::new(GAME) };
    stage.world.recorder.set_status(buffering, issues);
    let both = |app: &crate::app::App| {
        let issues = app.link.status().is_some_and(|status| status.health.len() == 2);
        issues && app.settings.detected_games().1 >= 1
    };
    stage.until("both issues and the detected game to arrive", both);
    stage.settle();
    assert_eq!(
        stage.state_line(),
        format!("{NAME}, keeping the last 1:30"),
        "the detected game's name"
    );
    stage.check_frame();
    stage.audit("Clips with a long game name and two issues");
    for (page, screen) in [
        (Page::Settings(Section::Games), "Games with a long game name and two issues"),
        (Page::Settings(Section::Recording), "Recording with a long game name and two issues"),
    ] {
        stage.open(page);
        assert_eq!(stage.page(), page);
        stage.check_frame();
        stage.audit(screen);
    }
}
