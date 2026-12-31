//! Aimlabs: its facts and its code are the crate `game-aimlab`; `kit-game` brings both.

use backspin::prelude::*;

#[derive(Default)]
pub struct Aimlab;

impl Addon for Aimlab {
    fn setup(app: &mut Setup<Self>) {
        kit_game::install(app, &game_aimlab::GAME).done();
        app.may(Permission::Game, t!("may.game"));
    }
}

backspin::export!(Aimlab);
