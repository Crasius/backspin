//! Aim Lab: recorded as `AimLab_tb.exe`, auto clips of highscores from the replay file
//! the game writes after each finished run and the game's own history of every run
//! (`docs/games.md`, Aim Lab). The reader of those files and the history statement are module
//! `replay`; the folder watch, the history lookup and the highscore rule are the machinery's
//! (`bsp_integration::StatsDef`); the kind a highscore is, is this game's (module `events`).
//!
//! - **The folder** is `%USERPROFILE%\AppData\LocalLow\Statespace\aimlab_tb\Users\<id>\Replay`,
//!   Unity's persistent data path with one folder per signed-in player (`<id>`: 16 hex digits).
//!   The machinery takes the player whose replay
//!   folder was written last (`StatsRoot::LocalLowPlayers`).
//! - **A series** is a task in one mode. A replay file is named by its play id
//!   (`<uuid>.json`), which tells nothing of its task, so the series is read from the file.
//! - **The history** is `LocalDB\Klutch.bytes` in the player's folder, the game's `SQLite` database
//!   of every run: the replay folder keeps only the latest 50 runs (50 `.json` and 50 `.avro`
//!   files, while the database holds every run), so by itself it would call almost every run of an
//!   older task a highscore.
//! - **The executable** is `AimLab_tb.exe` in the install's root, a Unity player that ships its
//!   own `sqlite3.dll`.
//! - **Steam app 714010**, named "Aimlabs" in its app manifest with the install folder
//!   `Aim Lab` (`appmanifest_714010.acf`); the key of its art.
//! - **No modes, no HUD:** a task's run is the moment, and the replay file reports it exactly
//!   (rule `detect`, DT-01: the game's own data beats a detector).
//! - **Facets:** the task of each finished run (module `replay`, The facet). The game states it
//!   only in the run's file, so a clip that shows no finished run carries none.
#![forbid(unsafe_code)]

pub mod events;
mod replay;

bsp_i18n::catalog!("en", "de", "es");

use bsp_i18n::text;
use bsp_integration::{Code, Game, HistoryDef, SourceAbout, StatsDef, StatsReader, StatsRoot};
use bsp_model::game::GameSource;

pub use replay::{BEST_EARLIER, read, series_prefix};

/// Aim Lab (crate doc).
pub const GAME: Game = Game {
    words: &WORDS,
    id: "aimlab",
    name: "Aimlabs",
    executables: &["AimLab_tb.exe"],
    steam_app_id: Some(714_010),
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
        root: StatsRoot::LocalLowPlayers(&["Statespace", "aimlab_tb", "Users"]),
        folder: &["Replay"],
        series_word: "task",
        history: Some(HistoryDef {
            database: &["LocalDB", "Klutch.bytes"],
            best_earlier: BEST_EARLIER,
        }),
        highscore: events::HIGHSCORE.id,
    }),
    log: None,
    report: None,
    hud: None,
    code: Code { stats: Some(StatsReader { series_prefix, read }), ..Code::NONE },
};
