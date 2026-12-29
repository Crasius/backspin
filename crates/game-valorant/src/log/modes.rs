//! VALORANT's match modes and map names as its log names them (module `log`).
//!
//! - **A mode is a game-mode asset path.** The map-load line carries the match's URL, and its
//!   `game=` option names the mode's asset below `/Game/GameModes/`; a mode is the folder the asset
//!   lies in. Deathmatch's path is \[measured\]; the others, Team Deathmatch's `HURM` among them,
//!   follow the community's lists \[untested\].
//! - **Defaults** (our own): on where a round is a real round (the bomb modes,
//!   Swiftplay, Spike Rush, Replication), off where kills are cheap (Deathmatch, Team
//!   Deathmatch, Escalation) and in the Range. Competitive, Unrated, Premier and custom games
//!   share the bomb mode's path, so they are one switch; nothing in the log tells them apart.
//! - **A mode we do not know** (Skirmish, Snowball Fight, a rotating mode) is "Other modes"
//!   without a switch, on, as CS2's; its clips carry the asset's folder as their mode.
//! - **Rounds.** The modes played in rounds start their first round when the match is known; a
//!   mode without rounds states none of its own (module `log`, Rounds).
//! - **Maps** are the code names the log uses (`Pitt`), shown by the names the players know
//!   (`Pearl`). The table follows the community's map list and is not tested; a code it
//!   does not hold is shown as the log names it.

use bsp_i18n::{Text, text};
use bsp_model::game::ModeDef;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

const fn mode(key: &'static str, label: Text, on_by_default: bool) -> ModeDef {
    ModeDef { key, label, in_a_match: label, on_by_default, switch: true }
}

/// Every mode, in the order the settings list them: the defaults that are on first.
pub static MODES: [ModeDef; 9] = [
    mode("standard", text!("modes.standard"), true),
    mode("swiftplay", text!("modes.swiftplay"), true),
    mode("spike_rush", text!("modes.spike_rush"), true),
    mode("replication", text!("modes.replication"), true),
    mode("deathmatch", text!("modes.deathmatch"), false),
    mode("team_deathmatch", text!("modes.team_deathmatch"), false),
    mode("escalation", text!("modes.escalation"), false),
    ModeDef {
        key: "range",
        label: text!("modes.range.label"),
        in_a_match: text!("modes.range.in_a_match"),
        on_by_default: false,
        switch: true,
    },
    ModeDef {
        key: "other",
        label: text!("modes.other.label"),
        in_a_match: text!("modes.other.in_a_match"),
        on_by_default: true,
        switch: false,
    },
];

/// Where the game-mode assets lie; a mode's path starts with it.
const GAME_MODES: &str = "/Game/GameModes/";

/// The folder below [`GAME_MODES`] of each known mode, its place in [`MODES`] and whether it is
/// played in rounds (module doc).
const PATHS: [(&str, usize, bool); 8] = [
    ("Bomb/", 0, true),
    ("_Development/Swiftplay_EndOfRoundCredits/", 1, true),
    ("QuickBomb/", 2, true),
    ("OneForAll/", 3, true),
    ("Deathmatch/", 4, false),
    ("HURM/", 5, false),
    ("GunGame/", 6, false),
    ("ShootingRange/", 7, false),
];

/// The code names of the maps and the names players know them by (module doc, Maps).
const MAPS: [(&str, &str); 18] = [
    ("Ascent", "Ascent"),
    ("Duality", "Bind"),
    ("Bonsai", "Split"),
    ("Triad", "Haven"),
    ("Port", "Icebox"),
    ("Foxtrot", "Breeze"),
    ("Canyon", "Fracture"),
    ("Pitt", "Pearl"),
    ("Jam", "Lotus"),
    ("Juliett", "Sunset"),
    ("Infinity", "Abyss"),
    ("Rook", "Corrode"),
    ("Range", "The Range"),
    ("HURM_Alley", "District"),
    ("HURM_Yard", "Piazza"),
    ("HURM_Bowl", "Kasbah"),
    ("HURM_Helix", "Drift"),
    ("HURM_HighTide", "Glitch"),
];

/// A match's mode as its log names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Mode {
    #[serde(serialize_with = "key_of", deserialize_with = "of_key")]
    pub(crate) def: &'static ModeDef,
    pub(crate) rounds: bool,
}

impl Mode {
    /// The mode of the asset path `path` and the asset's folder below `/Game/GameModes/`
    /// (`Deathmatch`), for the recorder's log and a mode we do not know (module doc); `None` for
    /// a value that is no game-mode path.
    pub(crate) fn of(path: &str) -> Option<(Mode, &str)> {
        let below = path.strip_prefix(GAME_MODES)?;
        let folder = below.rfind('/').and_then(|end| below.get(..end)).filter(|f| !f.is_empty())?;
        let known = PATHS.iter().find(|(prefix, ..)| below.starts_with(prefix));
        let other = Mode { def: &MODES[8], rounds: false };
        let mode =
            known.map_or(other, |(_, at, rounds)| Mode { def: &MODES[*at], rounds: *rounds });
        Some((mode, folder))
    }
}

/// `def` by its key, for the memory of the log's reader (`bsp_integration::Memory`).
#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde hands a field by reference")]
fn key_of<S: Serializer>(def: &&'static ModeDef, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(def.key)
}

fn of_key<'de, D: Deserializer<'de>>(from: D) -> Result<&'static ModeDef, D::Error> {
    let key = String::deserialize(from)?;
    let known = MODES.iter().find(|def| def.key == key);
    known.ok_or_else(|| de::Error::custom("no mode has this key"))
}

/// The map the code name `code` stands for (module doc, Maps).
pub(crate) fn map_name(code: &str) -> &str {
    MAPS.iter().find(|(known, _)| *known == code).map_or(code, |(_, name)| name)
}
