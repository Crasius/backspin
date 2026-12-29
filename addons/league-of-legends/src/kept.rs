//! The words that are kept with a match: written in English, read in the user's language
//! (`kit_matches`, In every language).

use backspin::prelude::*;

pub const MINIONS: Text = text!("stat.minions");
pub const MINIONS_A_MINUTE: Text = text!("stat.minions_a_minute");
pub const PARTICIPATION: Text = text!("stat.participation");
pub const DAMAGE: Text = text!("stat.damage");
pub const BLUE: Text = text!("team.blue");
pub const RED: Text = text!("team.red");
pub const PLAYERS: Text = text!("team.all");
pub const DOUBLE: Text = text!("run.double");
pub const TRIPLE: Text = text!("run.triple");
pub const QUADRA: Text = text!("run.quadra");
pub const PENTA: Text = text!("run.penta");
pub const RIFT: Text = text!("mode.rift");
pub const SWIFTPLAY: Text = text!("mode.swiftplay");
pub const MAYHEM: Text = text!("mode.mayhem");
pub const ARENA: Text = text!("mode.arena");
pub const ONE_FOR_ALL: Text = text!("mode.one_for_all");
pub const SPELLBOOK: Text = text!("mode.spellbook");
pub const NEXUS_BLITZ: Text = text!("mode.nexus_blitz");
pub const TUTORIAL: Text = text!("mode.tutorial");
pub const CUSTOM: Text = text!("mode.custom");
pub const NORMAL: Text = text!("mode.normal");
pub const RANKED_SOLO: Text = text!("mode.ranked_solo");
pub const RANKED_FLEX: Text = text!("mode.ranked_flex");
pub const QUICKPLAY: Text = text!("mode.quickplay");
pub const CLASH: Text = text!("mode.clash");
pub const BOTS: Text = text!("mode.bots");

pub const ALL: &[Text] = &[
    MINIONS,
    MINIONS_A_MINUTE,
    PARTICIPATION,
    DAMAGE,
    BLUE,
    RED,
    PLAYERS,
    DOUBLE,
    TRIPLE,
    QUADRA,
    PENTA,
    RIFT,
    SWIFTPLAY,
    MAYHEM,
    ARENA,
    ONE_FOR_ALL,
    SPELLBOOK,
    NEXUS_BLITZ,
    TUTORIAL,
    CUSTOM,
    NORMAL,
    RANKED_SOLO,
    RANKED_FLEX,
    QUICKPLAY,
    CLASH,
    BOTS,
];
