//! KovaaK's: its facts and its code are the crate `game-kovaaks`; `kit-game` brings both.

use backspin::prelude::*;

#[derive(Default)]
pub struct Kovaaks;

impl Addon for Kovaaks {
    fn setup(app: &mut Setup<Self>) {
        kit_game::install(app, &game_kovaaks::GAME).done();
        app.may(Permission::Game, t!("may.game"));
    }
}

backspin::export!(Kovaaks);
