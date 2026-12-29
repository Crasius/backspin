//! A game's match modes as the user chooses them for auto clips (`settings::GameChoices`): each
//! game's integration crate lists its own ([`ModeDef`], CS2's in `game-cs2`), and its tracker
//! names the mode of the match it follows by one of them. A game without modes to choose lists
//! none, and its matches always make auto clips.
//!
//! - **One mode for what we do not know.** A game whose payload may name a mode we never saw
//!   lists one mode without a switch for it (CS2's "Other modes"): it follows its default, and no
//!   choice the user cannot see or change is kept for it.
//! - **Keys are stable.** [`ModeDef::key`] is what the settings file stores and what the
//!   integration status carries (`SourceState::ModeOff`); labels may change, keys never do.

use bsp_i18n::Text;
use serde::{Deserialize, Serialize};

use crate::kept::{self, Str};

/// One match mode of a game (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeDef {
    /// The settings file's key (`competitive`).
    #[serde(deserialize_with = "kept::text")]
    pub key: Str,
    /// The mode's name on its switch and in the summary ("Competitive and Premier").
    pub label: Text,
    /// The match in a sentence: "Auto clips are off in {this}." In a language with cases it has
    /// the one this sentence asks for (German: "in diesem Modus").
    pub in_a_match: Text,
    /// Whether the mode makes auto clips before the user chose.
    pub on_by_default: bool,
    /// Whether the settings show a switch for it (module doc, One mode for what we do not know).
    pub switch: bool,
}

impl ModeDef {
    /// The mode of `key` among `modes`.
    pub fn find<'a>(modes: &'a [Self], key: &str) -> Option<&'a Self> {
        modes.iter().find(|mode| mode.key == key)
    }
}
