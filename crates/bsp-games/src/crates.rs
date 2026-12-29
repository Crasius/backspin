//! The games as their crates declare them, for the tests and `detect-eval` (crate doc, From
//! packages): each `GAME` goes through its data form and gets its files from the repository's
//! `addons/<id>/game`, as its package has them.

use std::path::PathBuf;

use bsp_integration::Game;
use bsp_model::game::GameId;

use crate::{Known, Package, taken};

/// Every game crate's game, with its code.
static GAMES: &[&Game] = &[
    &game_cs2::GAME,
    &game_the_finals::GAME,
    &game_battlefield_6::GAME,
    &game_valorant::GAME,
    &game_apex_legends::GAME,
    &game_overwatch::GAME,
    &game_league::GAME,
    &game_deadlock::GAME,
    &game_dota2::GAME,
    &game_kovaaks::GAME,
    &game_aimlab::GAME,
];

/// The game `id` with its code: what its add-on runs, for a test to run it in this process
/// (`bsp_integration::Native`).
pub fn whole(id: &GameId) -> Option<&'static Game> {
    GAMES.iter().copied().find(|game| game.id == id.as_str())
}

/// The folder `game` of the package of `id`, found at run time below the crate cargo runs, or below
/// the folder the program was started in.
pub fn folder(id: &str) -> PathBuf {
    let here = std::env::var_os("CARGO_MANIFEST_DIR").map(|at| PathBuf::from(at).join("../.."));
    here.unwrap_or_default().join("addons").join(id).join("game")
}

/// `known` and every crate's game, switched on.
pub(crate) fn with_shipped(known: Vec<Known>) -> Vec<Known> {
    let written: Vec<_> = GAMES
        .iter()
        .map(|game| (game.to_json().expect("a game writes itself"), folder(game.id)))
        .collect();
    let packages: Vec<_> =
        written.iter().map(|(json, folder)| Package { json, folder, is_on: true }).collect();
    let (known, problems) = taken(known, &packages);
    assert!(problems.is_empty(), "{problems:?}");
    known
}

#[cfg(test)]
mod tests {
    use backspin_contract::CONTRACT;
    use backspin_contract::package::{Package, Setup};

    use super::*;

    /// What a player reads of each game that is read from the screen alone.
    const SCREEN_ONLY: [(&str, &str); 5] = [
        (
            "apex-legends",
            "Auto clips of your knocks and eliminations, read from the notice below the crosshair.",
        ),
        (
            "battlefield-6",
            "Auto clips of your multi-kills, read from the score tags beside the crosshair.",
        ),
        ("deadlock", "Auto clips of your kills, read from the badges at the top of the screen."),
        ("overwatch", "Auto clips of your eliminations, read from the notice below the crosshair."),
        ("the-finals", "Auto clips of your multi-kills, read from the banner below the crosshair."),
    ];

    /// The package of a game without code is data, so it is checked in; this holds it to its
    /// crate. `BACKSPIN_WRITE=1` writes the files anew after a crate changed.
    #[test]
    fn the_package_of_a_game_without_code_says_what_its_crate_says() {
        let without: Vec<_> = GAMES.iter().filter(|game| !game.code.is_some()).collect();
        assert_eq!(without.len(), SCREEN_ONLY.len());
        for game in without {
            let (_, description) =
                SCREEN_ONLY.iter().find(|(id, _)| *id == game.id).expect("it has a sentence");
            let package = Package {
                id: game.id.to_owned(),
                name: game.name.to_owned(),
                version: "1.0.0".to_owned(),
                contract: CONTRACT,
                description: (*description).to_owned(),
                author: "Northbyte".to_owned(),
                has_code: false,
                setup: Setup {
                    games: vec![game.to_json().unwrap()],
                    on_at_first: true,
                    ..Setup::default()
                },
                ..Package::default()
            };
            let file = folder(game.id).join("../addon.json");
            let text = serde_json::to_string_pretty(&package).unwrap() + "\n";
            if std::env::var_os("BACKSPIN_WRITE").is_some() {
                std::fs::write(&file, &text).unwrap();
            }
            let kept = std::fs::read_to_string(&file).unwrap_or_default().replace("\r\n", "\n");
            assert!(kept == text, "{}: write it anew with BACKSPIN_WRITE=1", file.display());
        }
    }
}
