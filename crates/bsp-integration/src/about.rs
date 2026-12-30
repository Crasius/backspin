//! How a game's auto clips are made, as its page tells the user: per source what it delivers
//! and which kinds it fires ([`SourceAbout`]), and for screen rules the HUD elements they read
//! ([`HudElement`]). Every game declares the same fields, so every game's page says the same
//! things at the same depth.
//!
//! - **Declared, not derived.** What a source delivers in player words and the parts of the HUD
//!   a profile reads are facts of the game's crate. A source's name, when it delivers (live,
//!   after each run, after each match), where it runs (this PC, or online from its provider) and
//!   its state are derived from its kind and the settings, never declared.
//! - **Checked against the data.** The `bsp-games` tests hold the declarations to the game:
//!   one [`SourceAbout`] per source and none more, every id a declared kind, every declared kind
//!   fired by a source (a streak through the kind it counts), and the elements to the sections of
//!   every shipped HUD profile ([`HudPart`]).

use bsp_i18n::Text;
use bsp_model::game::GameSource;
use bsp_model::kept::{self, Str};
use serde::{Deserialize, Serialize};

/// What one source of a game delivers (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceAbout {
    pub source: GameSource,
    /// What it delivers, in player words: "Your kills and deaths". At most six words (the
    /// `bsp-games` budget).
    pub delivers: Text,
    /// The ids of the kinds it fires; empty for a source that only gates (a log that states the
    /// match, its mode and its rounds).
    #[serde(default, deserialize_with = "kept::texts")]
    pub fires: &'static [Str],
}

/// One part of the HUD that a game's screen rules read (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HudElement {
    /// What the player calls it: "Kill feed". At most three words.
    pub name: Text,
    /// Where it stands on the screen: "top right". At most four words.
    pub place: Text,
    pub role: ElementRole,
    /// The sections of the HUD profiles that read it.
    #[serde(deserialize_with = "kept::list")]
    pub parts: &'static [HudPart],
}

/// What a HUD element gives the screen rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementRole {
    /// It fires these kinds.
    #[serde(deserialize_with = "kept::texts")]
    Fires(&'static [Str]),
    /// It only times the kind of this id, which another element fires.
    #[serde(deserialize_with = "kept::text")]
    Times(Str),
    /// It shows while the player is out, and the rules rest meanwhile.
    Pauses,
}

/// A section of a HUD profile (`bsp_detect::profile`): the rule that reads an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudPart {
    /// Words with a name (`banner`).
    Banner,
    /// The kill marker around the crosshair (`marker`).
    Marker,
    /// The emblem ring (`ring`).
    Ring,
    /// The player's tiles in a kill feed (`feed`).
    Feed,
    /// A row of discs (`discs`).
    Discs,
    /// The dead state's checks (`dead`).
    Dead,
    /// Two numbers beside the picture's middle, which the game's code asks for (`counts`).
    Counts,
}
