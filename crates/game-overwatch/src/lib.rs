//! Overwatch: recorded as `Overwatch.exe`, auto clips through screen rules, since
//! Blizzard publishes no local API for a match's events (rule `detect`; `docs/games.md`,
//! Overwatch). The crate holds data only: one HUD profile per HUD language under `game/hud/<code>/`
//! (`profile.json`, `manifest.json` and the 1-bit masks, DT-08), which `bsp-detect` loads and
//! checks, and the event kinds those profiles name (module `events`).
//!
//! - **The elimination notice.** For every elimination the player takes part in, the game shows
//!   a box below the crosshair with a skull and the eliminated player's name; the newest stands
//!   on top and pushes the older ones down. The English profile (`game/hud/en/`) reads the skull as
//!   the banner's word and the name beside it, so another name moves the skull and is the next
//!   event (`bsp_detect::fusion`), and takes the upper of two lines (`newest_on_top`). An assist
//!   is the same box with `ASSIST` before the name; the word, of a higher rank, names it, since
//!   the assist sign reads as a skull.
//! - **Colours.** The box is crimson in the role modes and magenta in Stadium: the text class,
//!   `ink`, asks for white and no hue, and the `plate` class for the box's red between the
//!   word and the name, which keeps the blue `SAVED` and grey `PERK EQUIPPED!` notices out.
//! - **Dead.** While the kill cam or death spectating shows (`RESPAWN IN` and the orange header),
//!   notices are someone else's and fire nothing. The Play of the Game shows neither, so its
//!   notices fire; the game's page says so ([`GAME`]'s `auto_clip_facts`), as it says that
//!   ultrawide pictures are not supported.
//! - **Not built.** The multi-kill callouts, the kill feed and a Play-of-the-Game check.
//!   Numbers, limits and what is still to be checked: `docs/games.md`, Overwatch.
//! - **Settings** ([`HudNeeds`]): the game runs in Steam's language of the app, read
//!   from its app manifest; `Settings_v0.ini` holds no language, and an install from Battle.net
//!   keeps it in the Battle.net app's settings, not known where, so its page shows the language
//!   list alone. The text class reads no hue, but the `plate` class reads the box's red and the
//!   dead rule's class the kill cam's orange, and the game's colour-blind modes are a filter
//!   over the whole picture: only the default colours, whose setting's place is not known.
//! - **Steam app 2357570** and `Overwatch.exe` were seen on a Steam install; the
//!   game also installs through Battle.net, which leaves no Steam art, so the crate ships its
//!   own.

pub mod events;

bsp_i18n::catalog!("en", "de", "es");

use bsp_i18n::text;
use bsp_integration::{
    Code, ColourNeed, ElementRole, Fact, FactKind, Game, HudDef, HudElement, HudLanguage, HudNeeds,
    HudPart, Setting, SettingFile, SettingRead, SourceAbout,
};
use bsp_model::game::GameSource;

/// Overwatch (crate doc).
pub const GAME: Game = Game {
    words: &WORDS,
    id: "overwatch",
    name: "Overwatch",
    executables: &["Overwatch.exe"],
    steam_app_id: Some(2_357_570),
    art_credit: Some(text!("credit")),
    modes: &[],
    rounds: false,
    round_ends: &[],
    auto_clip_facts: &[
        Fact {
            kind: FactKind::Screen,
            label: text!("facts.16_9_only.label"),
            hint: text!("facts.16_9_only.hint"),
        },
        Fact {
            kind: FactKind::Note,
            label: text!("facts.potg_clips.label"),
            hint: text!("facts.potg_clips.hint"),
        },
    ],
    about: &[SourceAbout {
        source: GameSource::ScreenRules,
        delivers: text!("sources.hud"),
        fires: &["kill", "assist"],
    }],
    hud_elements: &[
        HudElement {
            name: text!("hud.elimination_notice.name"),
            place: text!("hud.elimination_notice.place"),
            role: ElementRole::Fires(&["kill", "assist"]),
            parts: &[HudPart::Banner],
        },
        HudElement {
            name: text!("hud.kill_cam.name"),
            place: text!("hud.kill_cam.place"),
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
        languages: &[HudLanguage::of("en")],
        needs: HudNeeds {
            language: Some(Setting {
                file: SettingFile::SteamManifest,
                read: SettingRead::SteamLanguage,
            }),
            colours: ColourNeed::DefaultOnly(None),
        },
    }),
    code: Code::NONE,
};
