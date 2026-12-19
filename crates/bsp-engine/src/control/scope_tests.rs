//! What an engine sees (module `scope`): the recorder's engine every process and the registry's
//! games; a test's engine only its own processes, with its own game under an id of its own that
//! reads a named game's HUD profile. That a scoped watcher never sights a built-in game beside the
//! test's process is proven in `bsp_capture` (module `watcher`, Process scope); these tests prove
//! the engine hands its watcher the scope and lists the test's game, and that the scope's lookup
//! of a game's integration answers for a test's game as for a shipped one.

use bsp_model::game::GameSource;

use super::super::detect_tests::OWN_GAME;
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

/// The ids of the kinds `game` declares by the scope's lookup; `None` for a game it does not
/// know.
fn kinds_of(scope: &Scope, game: &str) -> Option<Vec<&'static str>> {
    let integration = scope.integration(&GameId::new(game))?;
    Some(integration.events.iter().map(|kind| kind.id).collect())
}

#[test]
fn the_recorders_engine_sees_every_process_and_lists_the_registered_games() {
    let scope = Scope::default();
    let listed = scope.listed();
    let registered: Vec<&str> = bsp_games::GAMES.iter().map(|game| game.id).collect();
    assert_eq!(ids(&listed), registered);
    assert_eq!(scope.watcher(listed, PathBuf::new()).processes(), None, "every process");
    let finals = GameId::new("the-finals");
    assert_eq!(hud_of(&scope, &finals), Some("the-finals"), "a game's own profile");
    assert_eq!(hud_of(&scope, &GameId::new("aim-trainer")), None, "a game the registry lacks");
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

#[test]
fn a_games_integration_is_the_scopes_own_before_the_registered_one() {
    let registered = |game: &str| {
        let game = bsp_games::by_id(&GameId::new(game)).expect("a registered game");
        Some(game.events.iter().map(|kind| kind.id).collect::<Vec<_>>())
    };
    let recorder = Scope::default();
    assert_eq!(kinds_of(&recorder, "cs2"), registered("cs2"), "a registered game's own kinds");
    assert_eq!(kinds_of(&recorder, "fortnite"), Some(Vec::new()), "listed, without sources");
    assert_eq!(kinds_of(&recorder, OWN_GAME.id), None, "a game nobody declares");

    // A test game under an id of its own reads the named game's kinds; one that brings its
    // integration is listed with it and answers with its own kinds.
    let scope = Scope::only(vec![OWN_PID]).with_game(test_game(), "the-finals");
    assert_eq!(kinds_of(&scope, "bsp-e2e-pattern"), registered("the-finals"));
    let scope = scope.with_integration(&OWN_GAME);
    assert_eq!(kinds_of(&scope, OWN_GAME.id), Some(vec!["objective"]), "its own kinds");
    assert_eq!(kinds_of(&scope, "cs2"), registered("cs2"), "the registered games stay");
    assert_eq!(ids(&scope.listed()).last(), Some(&OWN_GAME.id), "listed after the others");
    let listed = scope.listed();
    let own = listed.games().iter().find(|game| game.id.as_str() == OWN_GAME.id).unwrap();
    assert!(own.sources.is_empty(), "with the sources it declares: none");
}
