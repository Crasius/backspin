//! The event kinds League of Legends declares: what its tracker derives from the Live
//! Client Data API's events (module `tracker`), each kind with its words, its mark, its shipped
//! clip values and its weight (`bsp_model::event`, module `def`).
//!
//! - **The multi-kill is a streak of kills without tiers**: League has no rounds, so the target
//!   goes by the least kills of a fight. It is only declared: the trigger policy counts
//!   a fight's kills itself, and no event has this kind, not for the multi-kill the game itself
//!   announces (`Multikill`) either. A count of five reads "Ace", as it did before the kinds
//!   were declared.
//! - **No headshots, no rounds:** the game has neither.

use bsp_i18n::text;
use bsp_model::event::{ClipDefault, EventDef, Mark, Role, ValueWords, Words};

/// Several kills in one fight; no source sends its count (module doc).
pub static MULTI_KILL: EventDef = EventDef {
    id: "multi_kill",
    words: Words {
        one: text!("events.multi_kill.one"),
        many: text!("events.multi_kill.many"),
        title: text!("events.multi_kill.title"),
        hint: None,
    },
    value: Some(ValueWords {
        pattern: text!("events.multi_kill.count"),
        named: &[(5, text!("events.multi_kill.ace"))],
    }),
    mark: Mark::Diamond,
    clip: ClipDefault::new(true, 12, 4),
    role: Role::Streak { of: "kill", tiers: &[] },
    counts_as: None,
    weight: 40,
};

/// A kill.
pub static KILL: EventDef = EventDef {
    id: "kill",
    words: Words {
        one: text!("events.kill.one"),
        many: text!("events.kill.many"),
        title: text!("events.kill.title"),
        hint: None,
    },
    value: None,
    mark: Mark::Diamond,
    clip: ClipDefault::new(false, 10, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 40,
};

/// The player's side won the match.
pub static MATCH_WIN: EventDef = EventDef {
    id: "match_win",
    words: Words {
        one: text!("events.match_win.one"),
        many: text!("events.match_win.many"),
        title: text!("events.match_win.title"),
        hint: None,
    },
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
    words: Words {
        one: text!("events.death.one"),
        many: text!("events.death.many"),
        title: text!("events.death.title"),
        hint: None,
    },
    value: None,
    mark: Mark::Cross,
    clip: ClipDefault::new(false, 10, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 0,
};

/// The player helped with a kill.
pub static ASSIST: EventDef = EventDef {
    id: "assist",
    words: Words {
        one: text!("events.assist.one"),
        many: text!("events.assist.many"),
        title: text!("events.assist.title"),
        hint: None,
    },
    value: None,
    mark: Mark::TriangleUp,
    clip: ClipDefault::new(false, 8, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 6,
};

/// League of Legends's kinds in the order its page lists their targets.
pub const EVENTS: &[&EventDef] = &[&MULTI_KILL, &KILL, &MATCH_WIN, &DEATH, &ASSIST];
