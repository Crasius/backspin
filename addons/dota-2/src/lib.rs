//! Dota 2: its facts and its code are the crate `game-dota2`; `kit-game` brings both.

use backspin::prelude::*;

#[derive(Default)]
pub struct Dota2;

impl Addon for Dota2 {
    fn setup(app: &mut Setup<Self>) {
        kit_game::install(app, &game_dota2::GAME).done();
    }
}

backspin::export!(Dota2);
