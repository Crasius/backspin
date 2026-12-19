//! Battlefield 6: recorded as `bf6.exe`, auto clips through screen rules, since the game
//! has no official local API (rule `detect`; `docs/games.md`, Battlefield 6). The crate holds
//! data only: one HUD profile per HUD language under `hud/<code>/` (`profile.json`,
//! `manifest.json` and the 1-bit text masks, DT-08), which `bsp-detect` loads and checks, and the
//! event kinds those profiles name (module `events`).
//!
//! - **The score tags.** The game shows what the player just scored as a row of boxed tags left
//!   of and below the crosshair. The English profile (`hud/en/`, made on 2560 × 1440 at the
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
//! - **What the HUD rules need of the game's settings** ([`HUD_NEEDS`]):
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

use bsp_integration::language::steam_manifest_language;
use bsp_integration::{
    ColourNeed, ElementRole, Fact, FactKind, Game, HudDef, HudElement, HudNeeds, HudPart, Setting,
    SettingFile, SourceAbout, hud_language,
};
use bsp_model::game::GameSource;

/// The tile's built-in picture for an install from the EA app, which leaves no Steam
/// art: Steam's store header of the game, 460 by 215.
pub const ART_HEADER: &[u8] = include_bytes!("../art/header.jpg");
/// The banner's built-in picture: Steam's library hero of the game, 1280 wide.
pub const ART_HERO: &[u8] = include_bytes!("../art/hero.jpg");
/// The credit of the built-in art: whose pictures they are.
pub const ART_CREDIT: &str =
    "Battlefield 6 art \u{a9} Electronic Arts. EA does not endorse or sponsor this project.";

/// Battlefield 6 (crate doc).
pub const GAME: Game = Game {
    id: "battlefield-6",
    name: "Battlefield 6",
    executables: &["bf6.exe"],
    steam_app_id: Some(2_807_960),
    modes: &[],
    rounds: false,
    round_ends: &[],
    auto_clip_facts: &[Fact {
        kind: FactKind::Unsupported,
        label: "No REDSEC",
        hint: "Battle Royale is not supported yet.",
    }],
    about: &[SourceAbout {
        source: GameSource::ScreenRules,
        delivers: "Your kills, headshots and assists",
        fires: &["kill", "headshot", "assist"],
    }],
    hud_elements: &[HudElement {
        name: "Score tags",
        place: "beside the crosshair",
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
        languages: &[hud_language!(
            "en",
            "English",
            ["profile.json", "manifest.json", "kill.png", "headshot.png", "damage.png"]
        )],
    }),
};

/// What Battlefield 6's HUD rules need of its settings (crate doc).
pub const HUD_NEEDS: HudNeeds = HudNeeds {
    language: Some(Setting { file: SettingFile::SteamManifest, read: steam_language }),
    colours: ColourNeed::Any,
};

/// Steam's language of the game from its app manifest's text.
fn steam_language(text: &str) -> Option<String> {
    steam_manifest_language(text).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_is_steams_choice_for_the_app() {
        let read = HUD_NEEDS.language.unwrap().read;
        let manifest = r#""AppState" { "appid" "2807960" "UserConfig" { "language" "french" } "MountedConfig" { "language" "english" } }"#;
        assert_eq!(read(manifest).as_deref(), Some("fr"));
        assert_eq!(read(r#""AppState" { "appid" "2807960" }"#), None);
    }
}
