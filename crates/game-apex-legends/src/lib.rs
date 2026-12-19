//! Apex Legends: recorded as `r5apex_dx12.exe` (or the DirectX 11 build's
//! `r5apex.exe`), auto clips through screen rules. The game's own event stream, the `LiveAPI`,
//! sends events only in custom matches, and the game writes no log or match file to read
//! (rule `detect`, DT-01; `docs/games.md`, Apex Legends). The crate holds data only: one HUD
//! profile per HUD language under `hud/<code>/` (`profile.json`, `manifest.json` and the 1-bit
//! text masks, DT-08), which `bsp-detect` loads and checks, and the event kinds those profiles
//! name (module `events`).
//!
//! - **The notice.** The game answers each of the player's knocks, eliminations, assists and squad
//!   wipes with one line of text under the crosshair, at about 72 % of the picture's height: the
//!   white words `KNOCKED DOWN`, the skull and `ELIMINATED`, `ASSIST, KNOCKED DOWN` or
//!   `ASSIST, ELIMINATION`, then the enemy's name, red for the player's own knock or elimination
//!   and white for an assist; or `SQUAD WIPE` and the points it brings. The English profile
//!   (`hud/en/`, version 2) reads the words with their names (`bsp_detect::banner`): beside the
//!   knock and elimination words a name in red or in any bright colour, since enemy names can show
//!   pink, yellow or white; the assist words read whole even where a 1080p picture sets `ASSIST,`
//!   apart from the rest (an action's own word gap). Control's `+<n> RATINGS KILLED <name>` and
//!   `KILL ASSIST <name>` and the kill leader's `ELIMINATED KILL LEADER, <name>` count beside the
//!   red name only, since white point lines imitate their short words. The kill feed at the top
//!   right names every kill near the player and is not read.
//! - **The dead state.** After the player's death the game shows the death recap or the kill
//!   replay, then a teammate's view, under a black bar across the foot of the picture with the
//!   button hints (`Report Player`, `Skip`); a notice on it is someone else's. The profile
//!   enters the state on the bar and drops what fires while it shows (`bsp_detect::dead`).
//! - **Not built.** A death event, the match win, the ranked points, a mode
//!   facet and the `LiveAPI` for custom matches; why not, the numbers per mode, the limits and
//!   what is still to be checked: `docs/games.md`, Apex Legends.
//! - **What the HUD rules need of the game's settings** ([`HUD_NEEDS`]): the language
//!   Steam runs the game in, read from its app manifest; an install from the EA app keeps it in
//!   the EA app's settings, not known where, so its page shows the language list alone. The
//!   knock, elimination, assist and squad wipe lines read whatever the name's colour, so every
//!   colour mode: Control's lines and the kill leader's, which need the red name, are the
//!   exception, named on the game's page (`docs/games.md`, Apex Legends, Colour mode).
//! - **Steam app 1172470** and `r5apex_dx12.exe` were seen on a Steam install
//!   (`appmanifest_1172470.acf`); the game also installs through the EA app, which leaves no
//!   Steam art, so the crate ships its own.

pub mod events;

use bsp_integration::language::steam_manifest_language;
use bsp_integration::{
    ColourNeed, ElementRole, Fact, FactKind, Game, HudDef, HudElement, HudNeeds, HudPart, Setting,
    SettingFile, SourceAbout, hud_language,
};
use bsp_model::game::GameSource;

/// The tile's built-in picture for an install from the EA app, which leaves no Steam
/// art: Steam's library header of the game, 460 by 215, from a Steam library cache.
pub const ART_HEADER: &[u8] = include_bytes!("../art/header.jpg");
/// The banner's built-in picture: Steam's library hero of the game, scaled to 1280 wide.
pub const ART_HERO: &[u8] = include_bytes!("../art/hero.jpg");
/// The credit of the built-in art: whose pictures they are.
pub const ART_CREDIT: &str = "Apex Legends art \u{a9} Electronic Arts Inc. EA and Respawn do not \
                              endorse or sponsor this project.";

/// Apex Legends (crate doc).
pub const GAME: Game = Game {
    id: "apex-legends",
    name: "Apex Legends",
    executables: &["r5apex.exe", "r5apex_dx12.exe"],
    steam_app_id: Some(1_172_470),
    modes: &[],
    rounds: false,
    round_ends: &[],
    auto_clip_facts: &[Fact {
        kind: FactKind::Screen,
        label: "16:9 only",
        hint: "Ultrawide screens are not supported yet.",
    }],
    about: &[SourceAbout {
        source: GameSource::ScreenRules,
        delivers: "Your knocks, eliminations, wipes and assists",
        fires: &["knock", "kill", "squad_wipe", "assist"],
    }],
    hud_elements: &[
        HudElement {
            name: "Kill notice",
            place: "below the crosshair",
            role: ElementRole::Fires(&["knock", "kill", "squad_wipe", "assist"]),
            parts: &[HudPart::Banner],
        },
        HudElement {
            name: "Spectating bar",
            place: "foot of the screen",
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
            [
                "profile.json",
                "manifest.json",
                "knocked.png",
                "eliminated.png",
                "eliminated_kill_leader.png",
                "eliminated_plain.png",
                "killed.png",
                "kill_assist.png",
                "assist_elimination.png",
                "assist_elimination_plain.png",
                "assist_knocked.png",
                "squad_wipe.png"
            ]
        )],
    }),
};

/// What Apex Legends' HUD rules need of its settings (crate doc).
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

    /// The shape of a real `appmanifest_1172470.acf`: Steam's choice for the app.
    #[test]
    fn the_language_is_steams_choice_for_the_app() {
        let read = HUD_NEEDS.language.unwrap().read;
        let manifest = r#""AppState" { "appid" "1172470" "UserConfig" { "language" "english" } }"#;
        assert_eq!(read(manifest).as_deref(), Some("en"));
        assert_eq!(read(r#""AppState" { "appid" "1172470" }"#), None);
    }
}
