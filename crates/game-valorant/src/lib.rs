//! VALORANT: recorded as `VALORANT-Win64-Shipping.exe`. Riot serves no official local API for
//! the game, so its sources are (`docs/games.md`, VALORANT):
//!
//! - **The game's own log** (module [`log`], `GameSource::LogFile`): the match, its mode (the
//!   user's per-mode switches, [`log::MODES`]), its map, its rounds and its end, live, from
//!   `ShooterGame.log`. It states no kill: the log has none. When a match ended it hands the
//!   match over to the report ([`log::RiotMatch`]), when that runs.
//! - **Screen rules**, the live source of the kills (auto clips come live from the screen,
//!   not after the match): one HUD profile, `hud/any/`
//!   (`profile.json` and `manifest.json`, DT-08), which `bsp-detect` loads and checks, and the
//!   event kinds it names (module `events`): the player's kills and deaths. They obey
//!   the log's mode gate and rounds: a round is one clip, and a mode the user keeps off makes
//!   none. The multi-kill is counted from these kills per round (the trigger policy),
//!   so no word of the HUD is read.
//! - **The match report** (module [`riot`], `GameSource::MatchReport`): after
//!   each match the recorder asks Riot's match details for the player's kills, deaths, assists,
//!   round ceremonies and spike moments, with the session of the user's Riot Client, and cuts
//!   the match's auto clips from the held replay buffer. Off by default; the user's switch
//!   "Match data from Riot" turns it on, and while it runs the
//!   screen rules rest.
//!
//! - **The kill banner.** Each of the player's kills shows an emblem in a ring below the
//!   crosshair for about 1.5 s, drawn anew for the next kill. A weapon skin brings its own
//!   emblem and often a ring or frame of its own colours, so the profile reads the ring alone
//!   (`bsp_detect::ring`) by its shape: thin cells that stand out from the rows above and below
//!   them, of any hue (the class `edge`). One ring is one kill, its redraw the next.
//! - **The kill feed**, the second source of a kill and the only one of a death. The
//!   list top right shows every kill of the match as a tile, and the game marks the tiles of
//!   the player: the player's own highlight colour (yellow) behind the portrait at the tile's
//!   end, a bar at that end's edge and a nose pointing outwards, at the left end where the
//!   player killed and at the right end where the player died. `bsp_detect::feed` reads that
//!   mark by its shape in the class `own` and follows each marked tile up the list, so a tile
//!   is one event however long it shows, and the kills of a fast multi-kill, which the ring
//!   draws over each other, are one tile each. From the third kill of a streak a teal badge
//!   with the streak's numeral covers the nose; the profile's badge stands for it. A tile
//!   marked at both ends is the player acting on the player (an agent that revives itself)
//!   and is no event. A tile counts only on a slot of the list stacked from the top, so a
//!   marked player card or the death report below the list starts nothing. The feed is the
//!   source of kills and deaths; the ring only times a kill the feed lists (`bsp_detect::pair`)
//!   and never tells one alone.
//! - **No words.** The callouts of Deathmatch (`DOUBLE KILL` and up) are words in the HUD's
//!   language and are not read; their counts come from the kills. So the one profile serves every
//!   HUD language (its code `any`).
//! - **Watched banners.** A dead player in a round-based mode watches a teammate, whose kill
//!   banners show the same way; the profile's dead-state checks read the shape of the
//!   spectator's prompt line bottom left (its rows lit, the rows above and below clear, in white)
//!   and drop them; the feed marks no tile of a watched teammate, and the ring tells nothing
//!   alone.
//! - **Not built.** Headshots, assists (the feed marks the player's own assist icon the same
//!   way, smaller; not read), the spike, the round banners and the match result. Numbers, limits
//!   and what is still to be checked: `docs/games.md`, VALORANT.
//! - **What the HUD rules need of the game's settings** ([`HUD_NEEDS`]):
//!   - Its language: none; the profile reads no word.
//!   - The default colour mode: the feed's mark is the player's own highlight, read as a hue
//!     family from yellow to lime (a stream's saturation turns the yellow lime), and the streak
//!     badge as teal. A rule of shape and contrast alone, measured with any hue, read thousands
//!     of false marks inside the tiles. The
//!     enemy-highlight setting recolours outlines, not the feed, and footage with it reads as
//!     the rest; the colour-blind modes are in no footage seen.
//! - **No Steam app**: Riot's own client installs the game, so the crate ships its own art.

pub mod events;
pub mod log;
pub mod riot;

use bsp_integration::{
    ColourNeed, ElementRole, Game, HudDef, HudElement, HudNeeds, HudPart, LogDef, LogRoot,
    LogTrackerDef, SourceAbout, hud_language,
};
use bsp_model::game::GameSource;

/// The tile's built-in picture: a crop of Riot's loading-screen art of the map Ascent,
/// 460 by 215.
pub const ART_HEADER: &[u8] = include_bytes!("../art/header.jpg");
/// The banner's built-in picture: a wider crop of the same picture, 1280 by 413.
pub const ART_HERO: &[u8] = include_bytes!("../art/hero.jpg");
/// The credit of the built-in art: the notice Riot's "Legal Jibber Jabber" policy asks
/// a fan project that uses its assets to carry.
pub const ART_CREDIT: &str = "Backspin was created under Riot Games' \"Legal Jibber Jabber\" \
    policy using assets owned by Riot Games. Riot Games does not endorse or sponsor this project.";

/// VALORANT (crate doc).
pub const GAME: Game = Game {
    id: "valorant",
    name: "VALORANT",
    executables: &["VALORANT-Win64-Shipping.exe"],
    steam_app_id: None,
    modes: &log::MODES,
    rounds: true,
    round_ends: &[],
    auto_clip_facts: &[],
    about: &[
        SourceAbout { source: GameSource::LogFile, delivers: "Match, mode and rounds", fires: &[] },
        SourceAbout {
            source: GameSource::MatchReport,
            delivers: "Kills, assists, rounds and the spike",
            fires: &[
                "kill",
                "knife_kill",
                "first_blood",
                "death",
                "assist",
                "clutch",
                "team_ace",
                "flawless",
                "thrifty",
                "spike_plant",
                "spike_defuse",
                "match_win",
            ],
        },
        SourceAbout {
            source: GameSource::ScreenRules,
            delivers: "Your kills and deaths",
            fires: &["kill", "death"],
        },
    ],
    hud_elements: &[
        HudElement {
            name: "Kill feed",
            place: "top right",
            role: ElementRole::Fires(&["kill", "death"]),
            parts: &[HudPart::Feed],
        },
        HudElement {
            name: "Kill banner",
            place: "below the crosshair",
            role: ElementRole::Times("kill"),
            parts: &[HudPart::Ring],
        },
        HudElement {
            name: "Spectator prompt",
            place: "bottom left",
            role: ElementRole::Pauses,
            parts: &[HudPart::Dead],
        },
    ],
    events: events::EVENTS,
    gsi: None,
    poll: None,
    stats: None,
    log: Some(LogDef {
        root: LogRoot::LocalAppData,
        folder: &["VALORANT", "Saved", "Logs"],
        file: "ShooterGame.log",
        tracker: LogTrackerDef::of::<log::ValorantLog>(),
    }),
    report: Some(riot::REPORT),
    hud: Some(HudDef {
        languages: &[hud_language!("any", "any language", ["profile.json", "manifest.json"])],
    }),
};

/// What the profile needs of the game's settings (crate doc).
pub const HUD_NEEDS: HudNeeds = HudNeeds { language: None, colours: ColourNeed::DefaultOnly(None) };
