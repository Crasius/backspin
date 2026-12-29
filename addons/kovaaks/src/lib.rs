//! KovaaK's: its facts and its code are the crate `game-kovaaks`; `kit-game` brings both,
//! and `kit-runs` writes each run on its clips.

use backspin::prelude::*;

#[derive(Default)]
pub struct Kovaaks;

impl Addon for Kovaaks {
    fn setup(app: &mut Setup<Self>) {
        kit_runs::install(app, &game_kovaaks::GAME);
    }
}

backspin::export!(Kovaaks);
