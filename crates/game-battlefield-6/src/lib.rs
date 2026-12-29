//! Battlefield 6: recorded as `bf6.exe`, auto clips through screen rules, since the game
//! has no official local API (rule `detect`; `docs/games.md`, Battlefield 6). The crate holds
//! data only: one HUD profile per HUD language under `game/hud/<code>/` (`profile.json`,
//! `manifest.json` and the 1-bit text masks, DT-08), which `bsp-detect` loads and checks, and the
//! event kinds those profiles name (module `events`).
//!
//! - **The score tags.** The game shows what the player just scored as a row of boxed tags left
//!   of and below the crosshair. The English profile (`game/hud/en/`, made on 2560 × 1440 at the
//!   default HUD scale from public footage of Season 5) reads `KILL` and `HEADSHOT` as words
//!   that stand alone, their counts (`KILL x2`) as the word with a short run beside it, and
//!   `DAMAGE ASSIST` as `DAMAGE` with a second word beside it. The objective tags and the
//!   vehicle and equipment tags have other widths and shapes and raise nothing.
//! - **Ranks.** The tags stand side by side and a counted tag replaces its plain one, so the
//!   profile ranks them: the assist 0, a kill tag 1, a counted kill tag 2. The highest rank read
//!   on a tick names the row, and a lower one is no other banner while a banner lives
//!   (`bsp_detect::fusion`).
//! - **Colours.** The HUD's text has the colour the player chose, so the one class, `ink`, asks
//!   for bright text with local contrast and for no hue.
//! - **REDSEC is not supported**, and the game's page says so ([`GAME`]'s `auto_clip_facts`):
//!   its `KILL CONFIRMED` tag reads as a second kill tag, so one kill counts up to four times.
//! - **Not built.** REDSEC's own tags, the
//!   revive tags, a dead-state check and a second source that confirms a kill. Numbers, limits
//!   and what is still to be checked: `docs/games.md`, Battlefield 6.
//! - **What the HUD rules need of the game's settings** ([`HudNeeds`]):
//!   - Its language: the game has no language setting of its own; on Steam it runs in Steam's
//!     language of the app (Properties, Language) \[docs\], which Steam keeps as `"language"` in
//!     `"UserConfig"` of `appmanifest_2807960.acf` (`english` on an English install). Its
//!     settings file under `Documents\Battlefield 6\settings` holds only the audio language.
//!     An install from the EA app has no Steam manifest, so its language stays
//!     unknown.
//!   - Any colours: the one class, `ink`, asks for bright text with local contrast and no hue
//!     (Colours above), and the profile read white and yellow-green HUD text alike, so the
//!     game's colour-blind modes need no word (`docs/games.md`, Battlefield 6).
//! - **Steam app 2807960** is the id of the game's store page \[docs\]; `bf6.exe` is named by
//!   players' posts \[docs\] and is not checked on an install.

pub mod events;

bsp_i18n::catalog!("en", "de", "es");

use bsp_i18n::text;
use bsp_integration::{
    Code, ColourNeed, ElementRole, Fact, FactKind, Game, HudDef, HudElement, HudLanguage, HudNeeds,
    HudPart, Setting, SettingFile, SettingRead, SourceAbout,
};
use bsp_model::game::GameSource;

/// Battlefield 6 (crate doc).
pub const GAME: Game = Game {
    words: &WORDS,
    id: "battlefield-6",
    name: "Battlefield 6",
    executables: &["bf6.exe"],
    steam_app_id: Some(2_807_960),
    art_credit: Some(text!("credit")),
    modes: &[],
    rounds: false,
    round_ends: &[],
    auto_clip_facts: &[Fact {
        kind: FactKind::Unsupported,
        label: text!("facts.no_redsec.label"),
        hint: text!("facts.no_redsec.hint"),
    }],
    about: &[SourceAbout {
        source: GameSource::ScreenRules,
        delivers: text!("sources.hud"),
        fires: &["kill", "headshot", "assist"],
    }],
    hud_elements: &[HudElement {
        name: text!("hud.score_tags.name"),
        place: text!("hud.score_tags.place"),
        role: ElementRole::Fires(&["kill", "headshot", "assist"]),
        parts: &[HudPart::Banner],
    }],
    events: events::EVENTS,
    gsi: None,
    poll: None,
    stats: None,
    log: None,
    report: None,
    hud: Some(HudDef {
        languages: &[HudLanguage::of("en")],
        needs: HudNeeds {
            language: Some(Setting {
                file: SettingFile::SteamManifest,
                read: SettingRead::SteamLanguage,
            }),
            colours: ColourNeed::Any,
        },
    }),
    code: Code::NONE,
};
