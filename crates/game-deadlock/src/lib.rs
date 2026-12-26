//! Deadlock: recorded as `deadlock.exe`, auto clips through screen rules, since the game
//! has no official local API (rule `detect`; `docs/games.md`, Deadlock). The crate holds data
//! only: one HUD profile per HUD language under `hud/<code>/` (`profile.json`, `manifest.json`
//! and the 1-bit text masks, DT-08), which `bsp-detect` loads and checks, and the event kinds
//! those profiles name (module `events`).
//!
//! - **The badges.** The game answers every hero the player killed or helped to kill with a
//!   badge at the top centre: a red disc with the victim's icon, the word `KILL` or `ASSIST` and,
//!   where the mode has souls, the player's share of the bounty. A badge stays for a fixed
//!   while, and the badges of one fight stand side by side as a centred group. The profile
//!   (`hud/any/`, made on 2560 × 1440 at the default HUD scale from public English-HUD footage of
//!   the builds after the update of 2026-09-29) reads the two words as words that stand alone
//!   and the badges' red discs as a disc row (`bsp_detect::disc`), and counts them
//!   (`bsp_detect::tally`): a disc or a word is one badge, a disc names its kind by the
//!   word in it or by its colours, and a badge more than the ones known to be there is one
//!   event. Two more masks, `KIL` and `ASSIS`, are the words with their last letter under the
//!   dark bar that stands on some badges. The feed at the top left names every kill of the
//!   match and is not read.
//! - **The dead state.** While the player is dead and watches another hero, the badges on
//!   screen are that hero's. Two elements show only then, the `Respawn in:` label and the key
//!   hints of the spectator panel; the profile enters the state on both and holds it while
//!   both show, so the player's own badges during the death camera count and a watched hero's
//!   do not (`bsp_detect::dead`).
//! - **Kill and Multi-kill ship on, Assist off** (module `events`): the kills meet our DT-06
//!   targets on the held-out footage of profile version 2, the assists miss recall there; the
//!   Multi-kill is on. Events while the player is dead are not counted; the dead state holds
//!   them back.
//! - **Not built.** A death event, the objectives (Guardian, Walker, Patron and the others),
//!   Street Brawl's round result, a mode facet and a second source that confirms a kill; why
//!   not, the numbers, the limits and what is still to be checked: `docs/games.md`, Deadlock.
//! - **What the HUD rules need of the game's settings** ([`HUD_NEEDS`]):
//!   - Its language: none required, as for VALORANT.
//!     The badge words are not translated: German-HUD clips show `KILL` and
//!     `ASSIST`. The profile was measured on English-HUD footage plus ten badges of
//!     a German HUD; other languages are not checked (`docs/games.md`, Deadlock).
//!   - Its default colours: `KILL` is read by its red and `ASSIST` by its yellow, since a
//!     class without hue lost a word in front of a bright wall or sky, and the dead-state
//!     elements by their red and their pale tone; every measurement ran on the default palette,
//!     so the game's colour-blind options are not measured and count as not supported. Where the
//!     game keeps that setting is not known.
//! - **Steam app 1422450** is the app id of its manifest in a Steam library, where
//!   `deadlock.exe` lies in `game\bin\win64\`.

pub mod events;

bsp_i18n::catalog!("en", "de", "es");

use bsp_i18n::text;
use bsp_integration::{
    ColourNeed, ElementRole, Game, HudDef, HudElement, HudNeeds, HudPart, SourceAbout, hud_language,
};
use bsp_model::game::GameSource;

/// Deadlock (crate doc).
pub const GAME: Game = Game {
    id: "deadlock",
    name: "Deadlock",
    executables: &["deadlock.exe"],
    steam_app_id: Some(1_422_450),
    modes: &[],
    rounds: false,
    round_ends: &[],
    auto_clip_facts: &[],
    about: &[SourceAbout {
        source: GameSource::ScreenRules,
        delivers: text!("sources.hud"),
        fires: &["kill", "assist"],
    }],
    hud_elements: &[
        HudElement {
            name: text!("hud.kill_badges.name"),
            place: text!("hud.kill_badges.place"),
            role: ElementRole::Fires(&["kill", "assist"]),
            parts: &[HudPart::Banner, HudPart::Discs],
        },
        HudElement {
            name: text!("hud.respawn_label.name"),
            place: text!("hud.respawn_label.place"),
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
            "any",
            ["profile.json", "manifest.json", "kill.png", "kil.png", "assist.png", "assis.png"]
        )],
    }),
};

/// What Deadlock's HUD rules need of its settings (crate doc).
pub const HUD_NEEDS: HudNeeds = HudNeeds { language: None, colours: ColourNeed::DefaultOnly(None) };
