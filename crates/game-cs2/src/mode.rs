//! Counter-Strike 2's match modes as the user chooses them for auto clips: a closed set
//! with [`Cs2Mode::Other`] for every value we do not know. The payload reads `map.mode` and
//! `map.name` into one (`Cs2Map::match_mode`; module `payload`, Mode, holds the values and their
//! sources; `docs/games.md`, CS2).
//!
//! - **Premier is Competitive.** No documented or seen field tells Premier from Competitive,
//!   so they are one choice ("Competitive and Premier") and nothing guesses from the map pool.
//!   Not checked against a live Premier match.
//! - **Workshop maps** are one choice: a map the player or a community made, whatever game mode
//!   it runs in.
//! - **Defaults** (our own): on where a round is a real round against real opponents
//!   (Competitive and Premier, Wingman), off where kills are cheap or the map is not a match map
//!   (Casual, Deathmatch, Arms Race, Retakes, workshop maps).
//! - **A mode we do not know** ([`Cs2Mode::Other`]) has no switch on the page (the page lists the
//!   seven known ones), so it follows the default of every game, auto clips on, and no choice the
//!   user cannot see or change is kept for it.
//! - **On a clip** ([`Cs2Mode::on_a_clip`]) a known mode is its switch's label, so the library
//!   files a clip under the name the user chose its mode by ("Competitive and Premier": no
//!   field tells the two apart, so no clip claims one of them). A mode we do not know has no such
//!   word; its clips carry the value the game sent.

use bsp_i18n::{Text, text};
use bsp_model::game::ModeDef;
use serde::{Deserialize, Serialize};

/// One match mode of CS2 (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Cs2Mode {
    /// Competitive and Premier (module doc, Premier is Competitive).
    Competitive,
    Wingman,
    Casual,
    Deathmatch,
    ArmsRace,
    Retakes,
    /// A workshop or custom map, whatever its game mode.
    Workshop,
    /// A mode we do not know, or a payload that names none.
    Other,
}

impl Cs2Mode {
    /// The mode as the settings and the integration status know it.
    pub fn def(self) -> &'static ModeDef {
        match self {
            Self::Competitive => &MODES[0],
            Self::Wingman => &MODES[1],
            Self::Casual => &MODES[2],
            Self::Deathmatch => &MODES[3],
            Self::ArmsRace => &MODES[4],
            Self::Retakes => &MODES[5],
            Self::Workshop => &MODES[6],
            Self::Other => &MODES[7],
        }
    }

    /// The mode's word on a clip, in English as its file keeps it (module doc, On a clip); `None` for a mode we do not know.
    pub fn on_a_clip(self) -> Option<&'static str> {
        (self != Self::Other).then(|| self.def().label.source())
    }
}

const fn mode(key: &'static str, label: Text, on_by_default: bool) -> ModeDef {
    ModeDef { key, label, in_a_match: label, on_by_default, switch: true }
}

/// Every mode, in the order the settings list them: the defaults that are on first. The keys
/// are the settings file's.
pub static MODES: [ModeDef; 8] = [
    mode("competitive", text!("modes.competitive"), true),
    mode("wingman", text!("modes.wingman"), true),
    mode("casual", text!("modes.casual"), false),
    mode("deathmatch", text!("modes.deathmatch"), false),
    mode("arms_race", text!("modes.arms_race"), false),
    mode("retakes", text!("modes.retakes"), false),
    ModeDef {
        key: "workshop",
        label: text!("modes.workshop.label"),
        in_a_match: text!("modes.workshop.in_a_match"),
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
