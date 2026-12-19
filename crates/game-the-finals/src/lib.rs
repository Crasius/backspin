//! THE FINALS: recorded as `Discovery-d.exe` or `Discovery-e.exe`, auto clips through screen rules,
//! since the game has no official API (rule `detect`; `docs/games.md`, THE FINALS). A game update
//! replaced `Discovery.exe` with these two; with the old name alone the catalog misses the game,
//! which then runs as a detected game without its profile and makes no auto clip. The crate holds
//! data only: one HUD profile per HUD language under `hud/<code>/` (`profile.json`, `manifest.json`
//! and the 1-bit text masks, DT-08), which `bsp-detect` loads and checks, and the event kinds those
//! profiles name (module `events`).
//!
//! - **Languages.** The event banner's words are in the language the game is set to, so each
//!   language is a profile of its own, cut from clips of that language and measured on them
//!   (DT-06). Shipped: English (`hud/en/`, version 7: `ELIMINATED`, `ASSIST`, `REVIVE`, made on
//!   2560 × 1440 at the default HUD scale). A new language is a folder `hud/<code>/` and one
//!   line in [`GAME`]; the `bsp-games` tests load every language through the detector's loader.
//! - **Colours.** The word names the event; the name beside it may have any hue, since it has its
//!   team's colour, the modes differ in their teams and the game's colour-blind settings change
//!   the palette. The profile's three name classes, `warm`, `green` and `blue`, take
//!   every saturated hue between them and split the hues so that a surface of another third
//!   behind the banner cannot join the name. The two dead-state elements count in any of the
//!   three, at once in one class and once they stayed in two. Still read as colours: the white of the word,
//!   and that a name and a dead-state element are saturated and bright.
//! - **A kill's time.** The game shows its banners one after another, so an `ELIMINATED` banner
//!   can come seconds after its kill. The profile's `marker` reads the four crimson strokes the
//!   game draws around the crosshair on the frame of the player's kill, in a class of its own,
//!   `crimson`, since a hit marker has the same strokes in white and a headshot's in yellow; the
//!   banner's event then carries the marker's time.
//! - **What the HUD rules need of the game's settings** ([`HUD_NEEDS`]):
//!   - Its language: Unreal's culture, `Culture` in `[Internationalization]` of
//!     `%LOCALAPPDATA%\Discovery\Saved\Config\WindowsClient\GameUserSettings.ini` (`en` on an
//!     English install). The game takes it from Steam's language of the app, which is
//!     where Embark tells players to change it \[docs\]; the file holds what the game last ran
//!     with.
//!   - Its default colours: the profile reads the white of the word, the saturated names and
//!     dead-state elements, and the crimson kill marker, and every measurement ran on the
//!     game's default palette; its colour-blind modes (Deuteranopia, Protanopia, Tritanopia
//!     \[docs\]) are not measured, so they count as not supported. Where the game keeps that
//!     setting is not known: `GameUserSettings.ini` names none
//!     (`docs/games.md`, THE FINALS).
//! - **Steam app 2073850** is the app id of its manifest in a Steam library,
//!   the key of its art.

pub mod events;

use bsp_integration::language::ini_value;
use bsp_integration::{
    ColourNeed, ElementRole, Game, HudDef, HudElement, HudNeeds, HudPart, Setting, SettingFile,
    SourceAbout, hud_language,
};
use bsp_model::game::GameSource;

/// THE FINALS (crate doc).
pub const GAME: Game = Game {
    id: "the-finals",
    name: "THE FINALS",
    executables: &["Discovery-d.exe", "Discovery-e.exe"],
    steam_app_id: Some(2_073_850),
    modes: &[],
    rounds: false,
    round_ends: &[],
    auto_clip_facts: &[],
    about: &[SourceAbout {
        source: GameSource::ScreenRules,
        delivers: "Your kills, assists and revives",
        fires: &["kill", "assist", "revive"],
    }],
    hud_elements: &[
        HudElement {
            name: "Event banner",
            place: "below the crosshair",
            role: ElementRole::Fires(&["kill", "assist", "revive"]),
            parts: &[HudPart::Banner],
        },
        HudElement {
            name: "Kill marker",
            place: "around the crosshair",
            role: ElementRole::Times("kill"),
            parts: &[HudPart::Marker],
        },
        HudElement {
            name: "Respawn bar",
            place: "bottom right",
            role: ElementRole::Pauses,
            parts: &[HudPart::Dead],
        },
    ],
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
            ["profile.json", "manifest.json", "eliminated.png", "assist.png", "revive.png"]
        )],
    }),
};

/// What THE FINALS' HUD rules need of its settings (crate doc).
pub const HUD_NEEDS: HudNeeds = HudNeeds {
    language: Some(Setting {
        file: SettingFile::LocalAppData(&[
            "Discovery",
            "Saved",
            "Config",
            "WindowsClient",
            "GameUserSettings.ini",
        ]),
        read: culture,
    }),
    colours: ColourNeed::DefaultOnly(None),
};

/// The Unreal culture of `GameUserSettings.ini`'s text, already a language tag (`en`, `de-DE`).
fn culture(text: &str) -> Option<String> {
    ini_value(text, "Internationalization", "Culture").map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_is_the_culture_of_the_user_settings() {
        let read = HUD_NEEDS.language.unwrap().read;
        let settings = "[Internationalization]\r\nCulture=de\r\n\r\n[ScalabilityGroups]\r\nsg.ResolutionQuality=100\r\n";
        assert_eq!(read(settings).as_deref(), Some("de"));
        assert_eq!(read("[ScalabilityGroups]\nCulture=de\n"), None, "another section");
        assert_eq!(read(""), None);
    }
}
