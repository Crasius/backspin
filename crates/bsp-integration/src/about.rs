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

use bsp_model::game::GameSource;

/// What one source of a game delivers (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceAbout {
    pub source: GameSource,
    /// What it delivers, in player words: "Your kills and deaths". At most six words (the
    /// `bsp-games` budget).
    pub delivers: &'static str,
    /// The ids of the kinds it fires; empty for a source that only gates (a log that states the
    /// match, its mode and its rounds).
    pub fires: &'static [&'static str],
}

/// One part of the HUD that a game's screen rules read (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HudElement {
    /// What the player calls it: "Kill feed". At most three words.
    pub name: &'static str,
    /// Where it stands on the screen: "top right". At most four words.
    pub place: &'static str,
    pub role: ElementRole,
    /// The sections of the HUD profiles that read it.
    pub parts: &'static [HudPart],
}

/// What a HUD element gives the screen rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementRole {
    /// It fires these kinds.
    Fires(&'static [&'static str]),
    /// It only times the kind of this id, which another element fires.
    Times(&'static str),
    /// It shows while the player is out, and the rules rest meanwhile.
    Pauses,
}

/// A section of a HUD profile (`bsp_detect::profile`): the rule that reads an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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
}
