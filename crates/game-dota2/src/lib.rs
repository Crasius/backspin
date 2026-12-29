//! Dota 2: recorded as `dota2.exe`, auto clips through Valve's Game State Integration
//! (rule `anticheat`, AC-04; `docs/games.md`, Dota 2). The payload Dota 2 posts (module
//! `payload`) and the tracker that derives kills, assists, deaths and the match win
//! from it (module `tracker`). Dota 2 has no modes to choose, so its matches always make auto
//! clips once the user installed the integration. The event kinds it declares: module `events`.
//!
//! - **The config file** goes into `<Steam library>\steamapps\common\dota 2 beta\game\dota\cfg\
//!   gamestate_integration\`, whose last folder a fresh install lacks and the integration
//!   creates, and asks for `provider`, `map` and `player` only.
//! - **The launch option** `-gamestateintegration` must be set in Steam before Dota 2 posts
//!   \[docs\]; the settings row says so.
//! - **Steam app 570** is the `provider.appid` of its payloads \[docs\] and the key of its art.

pub mod events;
mod payload;
mod tracker;

bsp_i18n::catalog!("en", "de", "es");

use bsp_i18n::text;
use bsp_integration::{Code, Game, GsiDef, GsiTrackerDef, SourceAbout};
use bsp_model::game::GameSource;

pub use payload::{Dota2Map, Dota2Payload, Dota2Player, MatchId, Side};
pub use tracker::Dota2Tracker;

/// Dota 2 (crate doc).
pub const GAME: Game = Game {
    words: &WORDS,
    id: "dota-2",
    name: "Dota 2",
    executables: &["dota2.exe"],
    steam_app_id: Some(570),
    art_credit: None,
    modes: &[],
    rounds: false,
    round_ends: &[],
    auto_clip_facts: &[],
    about: &[SourceAbout {
        source: GameSource::LocalApiPush,
        delivers: text!("sources.game"),
        fires: &["kill", "assist", "death", "match_win"],
    }],
    hud_elements: &[],
    events: events::EVENTS,
    gsi: Some(GsiDef {
        install_dir: "dota 2 beta",
        config_dir: &["game", "dota", "cfg", "gamestate_integration"],
        config_dir_may_be_missing: true,
        launch_option: Some("-gamestateintegration"),
        components: &["provider", "map", "player"],
    }),
    poll: None,
    stats: None,
    log: None,
    report: None,
    hud: None,
    code: Code { push: Some(GsiTrackerDef::of::<Dota2Tracker>()), ..Code::NONE },
};
