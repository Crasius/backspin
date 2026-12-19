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

use bsp_model::game::ModeDef;

/// One match mode of CS2 (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

    /// The mode's word on a clip (module doc, On a clip); `None` for a mode we do not know.
    pub fn on_a_clip(self) -> Option<&'static str> {
        (self != Self::Other).then(|| self.def().label)
    }
}

const fn mode(key: &'static str, label: &'static str, on_by_default: bool) -> ModeDef {
    ModeDef { key, label, in_a_match: label, on_by_default, switch: true }
}

/// Every mode, in the order the settings list them: the defaults that are on first. The keys
/// are the settings file's.
pub static MODES: [ModeDef; 8] = [
    mode("competitive", "Competitive and Premier", true),
    mode("wingman", "Wingman", true),
    mode("casual", "Casual", false),
    mode("deathmatch", "Deathmatch", false),
    mode("arms_race", "Arms Race", false),
    mode("retakes", "Retakes", false),
    ModeDef {
        key: "workshop",
        label: "Workshop maps",
        in_a_match: "a workshop or custom map",
        on_by_default: false,
        switch: true,
    },
    ModeDef {
        key: "other",
        label: "Other modes",
        in_a_match: "this mode",
        on_by_default: true,
        switch: false,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_has_its_own_def_with_the_board_words_and_the_defaults() {
        let all = [
            Cs2Mode::Competitive,
            Cs2Mode::Wingman,
            Cs2Mode::Casual,
            Cs2Mode::Deathmatch,
            Cs2Mode::ArmsRace,
            Cs2Mode::Retakes,
            Cs2Mode::Workshop,
            Cs2Mode::Other,
        ];
        let keys: Vec<&str> = all.iter().map(|mode| mode.def().key).collect();
        let listed: Vec<&str> = MODES.iter().map(|mode| mode.key).collect();
        assert_eq!(keys, listed, "one def per mode, in the settings' order");
        let on: Vec<&str> = MODES.iter().filter(|m| m.on_by_default).map(|m| m.key).collect();
        assert_eq!(on, ["competitive", "wingman", "other"]);
        assert_eq!(Cs2Mode::Workshop.def().label, "Workshop maps", "the board's words");
        assert_eq!(MODES.iter().filter(|mode| mode.switch).count(), 7, "every known mode");
        assert_eq!(Cs2Mode::Workshop.def().in_a_match, "a workshop or custom map");
        assert_eq!(Cs2Mode::Deathmatch.def().in_a_match, "Deathmatch");
        let on_clips: Vec<Option<&str>> = all.iter().map(|mode| mode.on_a_clip()).collect();
        let labels: Vec<Option<&str>> =
            MODES.iter().map(|mode| mode.switch.then_some(mode.label)).collect();
        assert_eq!(on_clips, labels, "a clip is filed under its mode's switch, or under none");
    }
}
