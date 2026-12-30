//! The CS2 payload: the JSON body CS2 posts (Valve's "Counter-Strike: Global Offensive Game State
//! Integration" page, Game State Components; field names as in the community type definitions it
//! links). Only the components our config asks for are typed: `provider`, `map`, `round`,
//! `player` (`player_id`, `player_state` and `player_weapons`); `auth` is the listener's
//! (`bsp-events`). Every field is optional and unknown fields are ignored, so a payload of a newer game version still parses. `previously` and `added`, the
//! game's deltas against the last acknowledged payload, are not read: the tracker keeps its own
//! last state, which also holds after a timeout, when the game sends the full state without
//! deltas. Numbers are `i64`, so no value the game sends overflows a field.
//!
//! **Mode** ([`Cs2Map::match_mode`], [`Cs2Mode`]). Valve's GSI page documents
//! `map.mode` only as the match's "gamemode"; the values are the game modes' internal names of
//! Valve's "Game mode" page (CS2 section, 2025-10-24), which the community GSI types read from
//! `map.mode` too (`csgo-gsi` 0.3 `update/map.rs`, antonpup/CounterStrike2GSI `Nodes/Map.cs`)
//! \[docs\]: `competitive`, `scrimcomp2v2` (Wingman), `casual`, `deathmatch`,
//! `gungameprogressive` (Arms Race) and `custom`. Observed here: `competitive` in no live payload
//! yet; the recorder logs every match's raw values (`bsp-engine` module `gsi`). Not known:
//! - *Premier*: no source names a value of its own, so a Premier match reads as Competitive
//!   (not checked). A value of its own would read as Other until it is added here.
//! - *Retakes* is Valve's skirmish `retakes` on Casual \[docs\]; whether `map.mode` says
//!   `retakes` or `casual` is not checked. Both read as off by default.
//! - *Workshop maps*: a map name under `workshop/` (the folder CS:GO loaded them from,
//!   not tested) reads as Workshop whatever the mode, as does the `custom` mode.
//! - *Community servers* send the modes above; no field tells them apart from Valve's.
//!
//! **Weapons** ([`Cs2Weapon`]). Valve's GSI page names the component `player_weapons` ("list of
//! player weapons and weapon state", for a service that reacts to "every bullet fired") but
//! documents no field \[docs\]. The shape is the community type definitions' (`csgo-gsi` 0.3,
//! `src/update/player.rs`) \[docs\]: `player.weapons` maps `weapon_0`,
//! `weapon_1`, ... to `name` (`weapon_ak47`), `paintkit`, `type` (`Knife`, `Pistol`,
//! `Submachine Gun`, `Machine Gun`, `Rifle`, `SniperRifle`, `Shotgun`, `StackableItem`,
//! `Grenade`, `C4`; none for the Zeus), `state` (`holstered`, `active`, `reloading`),
//! `ammo_clip`, `ammo_clip_max` and `ammo_reserve`. That CS2 sends the same shape as
//! CS:GO is not checked.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use bsp_model::event::RoundState;

use crate::mode::Cs2Mode;

/// One POST body of CS2.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Cs2Payload {
    pub provider: Option<Cs2Provider>,
    pub map: Option<Cs2Map>,
    pub round: Option<Cs2Round>,
    /// The player while they play; the player they watch while they are dead or spectating.
    pub player: Option<Cs2Player>,
}

impl Cs2Payload {
    /// The state of the round the payload reports, for the trigger policy
    /// (`TriggerPolicy::on_round`): freeze time and live are a round played, `over` a round
    /// decided, whoever won. `None` outside a match (the menu sends no `map`), without a `round`
    /// and for a phase of a newer game version: such a payload says nothing about the round.
    pub fn round_state(&self) -> Option<RoundState> {
        self.map.as_ref()?;
        match self.round.as_ref()?.phase? {
            RoundPhase::Freezetime | RoundPhase::Live => Some(RoundState::Playing),
            RoundPhase::Over => Some(RoundState::Over),
            RoundPhase::Other => None,
        }
    }
}

/// The game client that sends: its app id and the steam id of the account that runs it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Cs2Provider {
    pub name: Option<String>,
    pub appid: Option<i64>,
    pub version: Option<i64>,
    pub steamid: Option<String>,
    pub timestamp: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Cs2Map {
    pub mode: Option<String>,
    pub name: Option<String>,
    pub phase: Option<MapPhase>,
    pub round: Option<i64>,
    pub team_ct: Option<Cs2TeamScore>,
    pub team_t: Option<Cs2TeamScore>,
}

impl Cs2Map {
    /// The match's mode for the user's per-mode choice (module doc, Mode): a workshop map by
    /// its name first, then `mode`; a value we do not know, or none, is [`Cs2Mode::Other`].
    pub fn match_mode(&self) -> Cs2Mode {
        let workshop = self.name.as_deref().is_some_and(|name| {
            name.get(..WORKSHOP.len()).is_some_and(|head| head.eq_ignore_ascii_case(WORKSHOP))
        });
        if workshop {
            return Cs2Mode::Workshop;
        }
        match self.mode.as_deref() {
            Some("competitive") => Cs2Mode::Competitive,
            Some("scrimcomp2v2") => Cs2Mode::Wingman,
            Some("casual") => Cs2Mode::Casual,
            Some("deathmatch") => Cs2Mode::Deathmatch,
            Some("gungameprogressive") => Cs2Mode::ArmsRace,
            Some("retakes") => Cs2Mode::Retakes,
            Some("custom") => Cs2Mode::Workshop,
            _ => Cs2Mode::Other,
        }
    }
}

/// The map-name prefix of a workshop map (module doc, Mode).
const WORKSHOP: &str = "workshop/";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MapPhase {
    Warmup,
    Live,
    /// Half time.
    Intermission,
    Gameover,
    #[serde(other)]
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Cs2TeamScore {
    pub score: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Cs2Round {
    pub phase: Option<RoundPhase>,
    /// `planted`, `defused` or `exploded`.
    pub bomb: Option<String>,
    pub win_team: Option<Team>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoundPhase {
    Freezetime,
    Live,
    Over,
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Team {
    #[serde(rename = "CT")]
    CounterTerrorists,
    #[serde(rename = "T")]
    Terrorists,
    /// Spectators or a value of a newer game version.
    #[serde(other)]
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Cs2Player {
    pub steamid: Option<String>,
    pub name: Option<String>,
    pub team: Option<Team>,
    /// `playing`, `menu` or `textinput`.
    pub activity: Option<String>,
    pub state: Option<Cs2PlayerState>,
    /// The `player_weapons` component by the game's keys (`weapon_0`, ...; module doc, Weapons).
    pub weapons: Option<BTreeMap<String, Cs2Weapon>>,
}

impl Cs2Player {
    /// The weapon in the player's hands (`state` `active` or `reloading`) with its key; `None`
    /// without the component or with none in hand.
    pub fn weapon_in_hand(&self) -> Option<(&str, &Cs2Weapon)> {
        let weapons = self.weapons.as_ref()?;
        let in_hand = |(_, weapon): &(&String, &Cs2Weapon)| {
            matches!(weapon.state, Some(WeaponState::Active | WeaponState::Reloading))
        };
        weapons.iter().find(in_hand).map(|(key, weapon)| (key.as_str(), weapon))
    }
}

/// One weapon of `player.weapons` (module doc, Weapons).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Cs2Weapon {
    /// `weapon_ak47`, `weapon_knife`, `weapon_taser`.
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<WeaponType>,
    pub state: Option<WeaponState>,
    /// The bullets in the magazine; none for a knife or a grenade.
    pub ammo_clip: Option<i64>,
    pub ammo_clip_max: Option<i64>,
}

impl Cs2Weapon {
    /// Whether it fires bullets: a pistol, a submachine gun, a machine gun, a rifle, a sniper
    /// rifle or a shotgun. A knife, a grenade, the bomb, the Zeus (no `type`) and a type of a newer
    /// version do not.
    pub fn is_gun(&self) -> bool {
        use WeaponType::{MachineGun, Pistol, Rifle, Shotgun, SniperRifle, SubmachineGun};
        matches!(
            self.kind,
            Some(Pistol | SubmachineGun | MachineGun | Rifle | SniperRifle | Shotgun)
        )
    }
}

/// A weapon's `type` (module doc, Weapons).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum WeaponType {
    Knife,
    Pistol,
    #[serde(rename = "Submachine Gun")]
    SubmachineGun,
    #[serde(rename = "Machine Gun")]
    MachineGun,
    Rifle,
    SniperRifle,
    Shotgun,
    StackableItem,
    Grenade,
    C4,
    /// A type of a newer game version.
    #[serde(other)]
    Other,
}

/// A weapon's `state` (module doc, Weapons).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WeaponState {
    Holstered,
    Active,
    Reloading,
    #[serde(other)]
    Other,
}

/// The `player_state` component: this round's numbers of the player in `player`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Cs2PlayerState {
    pub health: Option<i64>,
    pub armor: Option<i64>,
    pub money: Option<i64>,
    pub round_kills: Option<i64>,
    /// Headshot kills this round.
    pub round_killhs: Option<i64>,
    pub round_totaldmg: Option<i64>,
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A payload of `tests/fixtures/` (its README says how they were written).
    fn fixture(name: &str) -> Cs2Payload {
        let root = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
        let path = PathBuf::from(root).join("tests").join("fixtures").join(name);
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn the_round_state_is_played_from_freeze_time_and_over_once_decided_whoever_won() {
        let state = |name| fixture(name).round_state();
        assert_eq!(state("live_freezetime.json"), Some(RoundState::Playing));
        assert_eq!(state("live_kill.json"), Some(RoundState::Playing));
        assert_eq!(state("round_over_ct_win.json"), Some(RoundState::Over));
        assert_eq!(state("round_over_t_win.json"), Some(RoundState::Over));
        assert_eq!(state("menu.json"), None, "no match, no round");
        let unknown: Cs2Payload =
            serde_json::from_str(r#"{"map":{"phase":"live"},"round":{"phase":"paused"}}"#).unwrap();
        assert_eq!(unknown.round_state(), None, "a phase of a newer version says nothing");
    }

    /// The values of the module doc's sources, each in a map block as Valve's GSI page shows it
    /// (`"map": { "mode": ..., "name": ..., "phase": ... }`).
    #[test]
    fn each_documented_mode_value_reads_as_its_mode_and_a_workshop_map_by_its_name() {
        let mode = |mode: Option<&str>, name: &str| {
            let mode = mode.map_or(String::new(), |m| format!(r#""mode":"{m}","#));
            let json = format!(r#"{{"map":{{{mode}"name":"{name}","phase":"live"}}}}"#);
            let payload: Cs2Payload = serde_json::from_str(&json).unwrap();
            payload.map.unwrap().match_mode()
        };
        let rows = [
            (Some("competitive"), "de_mirage", Cs2Mode::Competitive),
            (Some("scrimcomp2v2"), "de_vertigo", Cs2Mode::Wingman),
            (Some("casual"), "de_dust2", Cs2Mode::Casual),
            (Some("deathmatch"), "de_mirage", Cs2Mode::Deathmatch),
            (Some("gungameprogressive"), "ar_baggage", Cs2Mode::ArmsRace),
            (Some("retakes"), "de_inferno", Cs2Mode::Retakes),
            (Some("custom"), "my_map", Cs2Mode::Workshop),
            (Some("competitive"), "workshop/3070244931/aim_map", Cs2Mode::Workshop),
            (Some("casual"), "Workshop/123/surf_map", Cs2Mode::Workshop),
            (Some("gungametrbomb"), "de_lake", Cs2Mode::Other),
            (Some("premier"), "de_ancient", Cs2Mode::Other),
            (None, "de_mirage", Cs2Mode::Other),
        ];
        for (value, name, expected) in rows {
            assert_eq!(mode(value, name), expected, "{value:?} on {name}");
        }
        assert_eq!(fixture("live_kill.json").map.unwrap().match_mode(), Cs2Mode::Competitive);
    }
}
