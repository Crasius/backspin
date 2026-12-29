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
