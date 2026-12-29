//! What a game's page shows about its auto clips beyond its sources: short
//! facts, each a badge under the game's banner, declared by the game's crate as data
//! ([`crate::Game::auto_clip_facts`]). What a source reads and what the HUD rules were made for
//! are no facts: the sources say the first (`crate::SourceAbout`, `crate::HudElement`) and the
//! language badge the second.
//!
//! - **A fact is a label and a hint.** The label is what the badge says, at most three words
//!   ("No REDSEC", "16:9 only"); the hint is one short sentence its tooltip shows. The settings
//!   page holds them to that budget (`ui-settings`, `logic::badges`).
//! - **The kind picks the sign.** A fact names what it is about ([`FactKind`]), never an icon:
//!   the page draws the sign of its kind, so every game's badges share one look.
//! - **No hedges.** A fact says what holds, not how often detection misses.

use bsp_i18n::Text;
use serde::{Deserialize, Serialize};

/// One fact of a game's auto clips (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub kind: FactKind,
    /// What the badge says: at most three words.
    pub label: Text,
    /// The badge's tooltip: one short sentence.
    pub hint: Text,
}

/// What a fact is about (module doc, The kind picks the sign).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactKind {
    /// The screen shape the rules need.
    Screen,
    /// A mode the auto clips do not work in.
    Unsupported,
    /// Anything else worth knowing.
    Note,
}
