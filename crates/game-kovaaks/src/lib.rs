//! KovaaK's: recorded as `FPSAimTrainer-Win64-Shipping.exe`, auto clips of highscores
//! from the stats file the game writes after each finished run (`docs/games.md`, KovaaK's). The
//! reader of those files is module `stats`; the folder watch and the highscore rule are the
//! machinery's (`bsp_integration::StatsDef`); the kind a highscore is, is this game's (module
//! `events`).
//!
//! - **The folder** is `<Steam library>\steamapps\common\FPSAimTrainer\FPSAimTrainer\stats`.
//! - **A series** is a scenario: every run file of `VT FlyTS Advanced S5` starts with
//!   `VT FlyTS Advanced S5 - Challenge - `, so a scenario's earlier runs are found by name. The
//!   folder holds every run the game ever wrote, so it is the game's history too.
//! - **The executable** is the one the game watcher sights
//!   (`FPSAimTrainer-Win64-Shipping.exe` in `FPSAimTrainer\Binaries\Win64`);
//!   `FPSAimTrainer.exe` in the install's root only starts it.
//! - **Steam app 824270**, named "KovaaK's" in its app manifest with the install folder
//!   `FPSAimTrainer` (`appmanifest_824270.acf`); the key of its art.
//! - **No modes, no HUD:** a scenario's run is the moment, and the stats file reports it exactly
//!   (rule `detect`, DT-01: the game's own data beats a detector).
//! - **Facets:** the scenario of each finished run (module `stats`, The facet). The game states
//!   it only in the run's file, so a clip that shows no finished run carries none.

pub mod events;
mod stats;

bsp_i18n::catalog!("en", "de", "es");

use bsp_i18n::text;
use bsp_integration::{Code, Game, SourceAbout, StatsDef, StatsReader, StatsRoot};
use bsp_model::game::GameSource;

pub use stats::{read, series_prefix};

/// KovaaK's (crate doc).
pub const GAME: Game = Game {
    words: &WORDS,
    id: "kovaaks",
    name: "KovaaK's",
    executables: &["FPSAimTrainer-Win64-Shipping.exe"],
    steam_app_id: Some(824_270),
    art_credit: None,
    modes: &[],
    rounds: false,
    round_ends: &[],
    auto_clip_facts: &[],
    about: &[SourceAbout {
        source: GameSource::StatsFiles,
        delivers: text!("sources.runs"),
        fires: &["highscore"],
    }],
    hud_elements: &[],
    events: events::EVENTS,
    gsi: None,
    poll: None,
    stats: Some(StatsDef {
        root: StatsRoot::SteamInstall("FPSAimTrainer"),
        folder: &["FPSAimTrainer", "stats"],
        series_word: "scenario",
        history: None,
        highscore: events::HIGHSCORE.id,
    }),
    log: None,
    report: None,
    hud: None,
    code: Code { stats: Some(StatsReader { series_prefix, read }), ..Code::NONE },
};
