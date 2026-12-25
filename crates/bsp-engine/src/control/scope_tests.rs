//! What a test's engine sees (module `scope`): only its own processes, with its own game under
//! an id of its own that reads a named game's HUD profile. That a scoped watcher never sights a
//! built-in game beside the test's process is proven in `bsp_capture` (module `watcher`, Process
//! scope); this test proves the engine hands its watcher the scope and lists the test's game.

use bsp_model::game::GameSource;

use super::*;

const OWN_PID: u32 = 40;

fn test_game() -> GameProfile {
    GameProfile {
        id: GameId::new("bsp-e2e-pattern"),
        name: "Pattern window".to_owned(),
        executables: vec!["bsp_engine-0123456789abcdef.exe".to_owned()],
        sources: vec![GameSource::ScreenRules],
    }
}

fn ids(catalog: &GameCatalog) -> Vec<&str> {
    catalog.games().iter().map(|game| game.id.as_str()).collect()
}

fn hud_of(scope: &Scope, game: &GameId) -> Option<&'static str> {
    scope.integration(game).map(|hud| hud.id)
}

#[test]
fn a_test_engine_sees_only_its_processes_and_its_game_runs_the_named_profile() {
    let scope = Scope::only(vec![OWN_PID]).with_game(test_game(), "the-finals");
    let listed = scope.listed();
    let ids = ids(&listed);
    assert_eq!(ids.last(), Some(&"bsp-e2e-pattern"), "after the registered games: {ids:?}");
    assert!(bsp_games::GAMES.iter().all(|game| game.id != "bsp-e2e-pattern"), "own id");
    assert_eq!(
        scope.watcher(listed, PathBuf::new()).processes(),
        Some(&[OWN_PID][..]),
        "its processes only"
    );
    assert_eq!(hud_of(&scope, &test_game().id), Some("the-finals"), "the named game's HUD");
    let finals = GameId::new("the-finals");
    assert_eq!(hud_of(&scope, &finals), Some("the-finals"), "a registered game keeps its own");
}
