//! Counter-Strike 2: recorded as `cs2.exe`, auto clips through Valve's Game State
//! Integration (rule `anticheat`, AC-04; `docs/games.md`, Counter-Strike 2). The payload CS2 posts
//! (module `payload`), the tracker that derives kills, headshots, one-taps, deaths,
//! round and match wins from it (module `tracker`), and the match modes the user chooses for
//! auto clips (module `mode`), and the event kinds it declares (module `events`).
//!
//! - **One look at the picture:** the payloads do not say who is alive, and a clutch needs it
//!   (module `clutch`). The HUD profile `hud/any/` of the game's package reads the two numbers of
//!   living players beside the clock and nothing else, and only while the tracker asks for them.
//!   It reads digits and brightness, so it needs no language and no colours of the game.
//! - **The config file** goes into `<Steam library>\steamapps\common\Counter-Strike Global
//!   Offensive\game\csgo\cfg\`, a folder every install has, and asks for `provider`, `map`,
//!   `round`, `player_id`, `player_state` and `player_weapons` (for one-taps).
//! - **Steam app 730** is the `provider.appid` of its payloads and the key of its art.

mod clutch;
pub mod events;
mod mode;
mod one_tap;
mod payload;
mod tracker;

bsp_i18n::catalog!("en", "de", "es");

use bsp_i18n::text;
use bsp_integration::{
    Code, ColourNeed, ElementRole, Game, GsiDef, GsiTrackerDef, HudDef, HudElement, HudLanguage,
    HudNeeds, HudPart, SourceAbout,
};
use bsp_model::game::GameSource;

pub use mode::{Cs2Mode, MODES};
pub use payload::{
    Cs2Map, Cs2Payload, Cs2Player, Cs2PlayerState, Cs2Provider, Cs2Round, Cs2TeamScore, Cs2Weapon,
    MapPhase, RoundPhase, Team, WeaponState, WeaponType,
};
pub use tracker::Cs2Tracker;

/// Counter-Strike 2 (crate doc).
pub const GAME: Game = Game {
    words: &WORDS,
    id: "cs2",
    name: "Counter-Strike 2",
    executables: &["cs2.exe"],
    steam_app_id: Some(730),
    art_credit: None,
    modes: &MODES,
    rounds: true,
    round_ends: &["round_win", "clutch", "match_win"],
    auto_clip_facts: &[],
    about: &[
        SourceAbout {
            source: GameSource::LocalApiPush,
            delivers: text!("sources.game"),
            fires: &["kill", "headshot", "one_tap", "death", "round_win", "match_win"],
        },
        SourceAbout {
            source: GameSource::ScreenRules,
            delivers: text!("sources.hud"),
            fires: &["clutch"],
        },
    ],
    hud_elements: &[HudElement {
        name: text!("hud.alive.name"),
        place: text!("hud.alive.place"),
        role: ElementRole::Fires(&["clutch"]),
        parts: &[HudPart::Counts],
    }],
    events: events::EVENTS,
    gsi: Some(GsiDef {
        install_dir: "Counter-Strike Global Offensive",
        config_dir: &["game", "csgo", "cfg"],
        config_dir_may_be_missing: false,
        launch_option: None,
        components: &["provider", "map", "round", "player_id", "player_state", "player_weapons"],
    }),
    poll: None,
    stats: None,
    log: None,
    report: None,
    hud: Some(HudDef {
        languages: &[HudLanguage::of("any")],
        needs: HudNeeds { language: None, colours: ColourNeed::Any },
    }),
    code: Code { push: Some(GsiTrackerDef::of::<Cs2Tracker>()), ..Code::NONE },
};
