//! The games as their crates declare them, for the tests and `detect-eval` (crate doc, From
//! packages): each `GAME` goes through its data form and gets its files from the repository's
//! `addons/<id>/game`, as its package has them.

use std::path::PathBuf;

use bsp_integration::Game;
use bsp_model::game::GameId;

use crate::{Package, Shelf, taken};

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

/// `shelf` and every crate's game, switched on.
pub(crate) fn with_shipped(shelf: Shelf) -> Shelf {
    let written: Vec<_> = GAMES
        .iter()
        .map(|game| (game.id, game.to_json().expect("a game writes itself"), folder(game.id)))
        .collect();
    let packages: Vec<_> = written
        .iter()
        .map(|(addon, json, folder)| Package { json, addon, folder, is_ours: true, is_on: true })
        .collect();
    let (shelf, problems) = taken(shelf, &packages, None);
    assert!(problems.is_empty(), "{problems:?}");
    shelf
}

#[cfg(test)]
mod tests {
    use backspin_contract::CONTRACT;
    use backspin_contract::package::{Package, Setup};

    use super::*;

    /// What the list of add-ons shows of a description (our own number): more is cut there.
    const SHOWN: usize = 60;

    /// The package of a game without code is data, so it is checked in; this holds it to its
    /// crate. What the player reads of it stands only there: what they get, in a short sentence.
    /// `BACKSPIN_WRITE=1` writes the files anew after a crate changed.
    #[test]
    fn the_package_of_a_game_without_code_says_what_its_crate_says() {
        for game in GAMES.iter().filter(|game| !game.code.is_some()) {
            let file = folder(game.id).join("../addon.json");
            let name = file.display();
            let kept = std::fs::read_to_string(&file).unwrap_or_else(|error| {
                panic!("{name}: {error}; put its `description` there");
            });
            let kept: Package = serde_json::from_str(&kept).unwrap();
            let length = kept.description.chars().count();
            assert!((1..=SHOWN).contains(&length), "{name}: {length} characters");
            let package = Package {
                id: game.id.to_owned(),
                name: game.name.to_owned(),
                version: "1.0.0".to_owned(),
                contract: CONTRACT,
                author: "Northbyte".to_owned(),
                has_code: false,
                setup: Setup {
                    games: vec![game.to_json().unwrap()],
                    enabled_by_default: true,
                    ..Setup::default()
                },
                ..kept.clone()
            };
            if std::env::var_os("BACKSPIN_WRITE").is_some() {
                let text = serde_json::to_string_pretty(&package).unwrap() + "\n";
                std::fs::write(&file, text).unwrap();
            } else {
                assert!(kept == package, "{name}: write it anew with BACKSPIN_WRITE=1");
            }
        }
    }
}
