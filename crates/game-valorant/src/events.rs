//! The event kinds VALORANT declares: what its match report states after a match
//! (module `riot`) and what its HUD profiles name live (`hud/<code>/`, the kill banner at the
//! bottom centre and the player's tiles in the kill feed), each kind with its words, its mark,
//! its shipped clip values and its weight (`bsp_model::event`, module `def`).
//!
//! - **Two sources, one set of kinds** (DT-01). The HUD profile reads the kill banner and the
//!   kill feed live and names `kill` and `death`; it runs by default. With the match report
//!   switched on, Riot's match details state the player's kills, deaths, assists, the round
//!   ceremonies, the spike and the match's result instead, and the clips are cut after the match.
//! - **One moment is one event** (DT-02): a knife kill is one `knife_kill` and a round's first
//!   kill by the player one `first_blood`, never a `kill` beside it; both count as a kill, so
//!   Kills and the multi-kill count them. A knife kill that is also the round's first is a knife
//!   kill: the rarer of the two.
//! - **The multi-kill is a streak of kills with tiers that is only declared**: no source sends a
//!   count. The trigger policy counts a round's kills itself, so a round's kills go by the tiers
//!   2K, 3K, 4K and Ace, five or more counting as Ace, the whole enemy team; in a mode
//!   without rounds (Deathmatch) by the least kills of a fight. Riot's `CeremonyAce` is
//!   therefore no kind of its own: the player's Ace is this streak's top tier, counted from the
//!   player's own kills, and a ceremony of the round may be a teammate's.
//! - **Ceremonies are facts of a round** (Riot's `roundCeremony`): Clutch is the player's (the
//!   player's team won the round, the player lived and every teammate died in it); Flawless,
//!   Thrifty and Team Ace are the player's team's. Each stands at its round's end.
//! - **No headshot:** match details state a kill's finishing damage, not where it hit, and the
//!   default banner's headshot sign is not on a weapon skin's emblem.
//! - **Defaults**: Knife kill and Clutch on, since the report states them exactly and each is
//!   a moment worth a clip. Kill and Multi-kill on and Death off, over the measured numbers:
//!   the held-out run gave the live kill rule a recall of 97.3 % and a
//!   precision of 96.0 %, and the death rule 96.8 % and 96.8 % (`docs/games.md`,
//!   VALORANT). First blood,
//!   Assist, the spike, Flawless, Thrifty, Team Ace and Match won off, since they come every
//!   round or say little of the player's own play, and stay markers in the clips the others
//!   make.

use bsp_model::event::{ClipDefault, EventDef, Mark, Role, ValueWords, Words};

/// Several kills in one round or fight; no source sends its count (module doc).
pub static MULTI_KILL: EventDef = EventDef {
    id: "multi_kill",
    words: Words { one: "Multi-kill", many: "Multi-kills", title: "multi-kill", hint: None },
    value: Some(ValueWords { pattern: "{n}K", named: &[(5, "Ace")] }),
    mark: Mark::Diamond,
    clip: ClipDefault::new(true, 12, 4),
    role: Role::Streak { of: "kill", tiers: &[2, 3, 4, 5] },
    counts_as: None,
    weight: 40,
};

/// One of the player's kills: in the report, every kill the other kinds do not name; live, the
/// player's tile in the kill feed and the kill banner at the bottom centre, one event for both.
pub static KILL: EventDef = EventDef {
    id: "kill",
    words: Words { one: "Kill", many: "Kills", title: "kill", hint: None },
    value: None,
    mark: Mark::Diamond,
    clip: ClipDefault::new(true, 10, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 40,
};

/// A kill whose finishing damage was the knife (Riot's `Melee`).
pub static KNIFE_KILL: EventDef = EventDef {
    id: "knife_kill",
    words: Words { one: "Knife kill", many: "Knife kills", title: "knife kill", hint: None },
    value: None,
    mark: Mark::Bullet,
    clip: ClipDefault::new(true, 10, 3),
    role: Role::Moment,
    counts_as: Some("kill"),
    weight: 43,
};

/// The player's kill that was the round's first kill.
pub static FIRST_BLOOD: EventDef = EventDef {
    id: "first_blood",
    words: Words { one: "First blood", many: "First bloods", title: "first blood", hint: None },
    value: None,
    mark: Mark::Plus,
    clip: ClipDefault::new(false, 10, 3),
    role: Role::Moment,
    counts_as: Some("kill"),
    weight: 41,
};

/// The player won the round as the last one standing of the team.
pub static CLUTCH: EventDef = EventDef {
    id: "clutch",
    words: Words {
        one: "Clutch",
        many: "Clutches",
        title: "clutch",
        hint: Some("You won a round as your team's last player alive"),
    },
    value: None,
    mark: Mark::Trophy,
    clip: ClipDefault::new(true, 20, 4),
    role: Role::Moment,
    counts_as: None,
    weight: 9,
};

/// Every player of the player's team killed someone in a round the team won.
pub static TEAM_ACE: EventDef = EventDef {
    id: "team_ace",
    words: Words {
        one: "Team ace",
        many: "Team aces",
        title: "team ace",
        hint: Some("Each of your team got a kill in a round you won"),
    },
    value: None,
    mark: Mark::Trophy,
    clip: ClipDefault::new(false, 20, 4),
    role: Role::Moment,
    counts_as: None,
    weight: 8,
};

/// The player's team won a round without losing a player.
pub static FLAWLESS: EventDef = EventDef {
    id: "flawless",
    words: Words { one: "Flawless", many: "Flawless rounds", title: "flawless", hint: None },
    value: None,
    mark: Mark::Trophy,
    clip: ClipDefault::new(false, 20, 4),
    role: Role::Moment,
    counts_as: None,
    weight: 7,
};

/// The player's team won a round with the cheaper loadout.
pub static THRIFTY: EventDef = EventDef {
    id: "thrifty",
    words: Words {
        one: "Thrifty",
        many: "Thrifty rounds",
        title: "thrifty",
        hint: Some("Your team won a round on a smaller buy"),
    },
    value: None,
    mark: Mark::Trophy,
    clip: ClipDefault::new(false, 20, 4),
    role: Role::Moment,
    counts_as: None,
    weight: 7,
};

/// The player defused the spike.
pub static SPIKE_DEFUSE: EventDef = EventDef {
    id: "spike_defuse",
    words: Words { one: "Spike defused", many: "Spike defuses", title: "defuse", hint: None },
    value: None,
    mark: Mark::TriangleUp,
    clip: ClipDefault::new(false, 12, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 6,
};

/// The player helped a teammate's kill.
pub static ASSIST: EventDef = EventDef {
    id: "assist",
    words: Words { one: "Assist", many: "Assists", title: "assist", hint: None },
    value: None,
    mark: Mark::Plain,
    clip: ClipDefault::new(false, 8, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 6,
};

/// The player planted the spike.
pub static SPIKE_PLANT: EventDef = EventDef {
    id: "spike_plant",
    words: Words { one: "Spike planted", many: "Spike plants", title: "plant", hint: None },
    value: None,
    mark: Mark::TriangleUp,
    clip: ClipDefault::new(false, 10, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 5,
};

/// The player's team won the match.
pub static MATCH_WIN: EventDef = EventDef {
    id: "match_win",
    words: Words { one: "Match won", many: "Match wins", title: "match won", hint: None },
    value: None,
    mark: Mark::Square,
    clip: ClipDefault::new(false, 20, 5),
    role: Role::Moment,
    counts_as: None,
    weight: 3,
};

/// The player died. It names no clip.
pub static DEATH: EventDef = EventDef {
    id: "death",
    words: Words { one: "Death", many: "Deaths", title: "death", hint: None },
    value: None,
    mark: Mark::Cross,
    clip: ClipDefault::new(false, 10, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 0,
};

/// VALORANT's kinds in the order its page lists their targets.
pub const EVENTS: &[&EventDef] = &[
    &MULTI_KILL,
    &KNIFE_KILL,
    &CLUTCH,
    &KILL,
    &FIRST_BLOOD,
    &TEAM_ACE,
    &FLAWLESS,
    &THRIFTY,
    &SPIKE_DEFUSE,
    &SPIKE_PLANT,
    &ASSIST,
    &MATCH_WIN,
    &DEATH,
];
