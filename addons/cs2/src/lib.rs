//! Counter-Strike 2: its facts and its code are the crate `game-cs2`; `kit-game` brings both.

use backspin::prelude::*;

#[derive(Default)]
pub struct Cs2;

impl Addon for Cs2 {
    fn setup(app: &mut Setup<Self>) {
        kit_game::install(app, &game_cs2::GAME).done();
        app.may(Permission::Game, t!("may.game"));
    }
}

backspin::export!(Cs2);
