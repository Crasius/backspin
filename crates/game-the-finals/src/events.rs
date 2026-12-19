//! The event kinds THE FINALS declares: what its HUD profiles name (`hud/<code>/`,
//! the banner's actions and the kill marker), each kind with its words, its mark, its shipped
//! clip values and its weight (`bsp_model::event`, module `def`).
//!
//! - **The multi-kill is a streak of kills that is only declared**: the HUD shows no count, so
//!   no source sends one. The trigger policy counts a fight's kills itself, and the target goes
//!   by the least kills of a fight.
//! - **No headshot:** the profile reads the banner's word, which is the same for every kill.

use bsp_model::event::{ClipDefault, EventDef, Mark, Role, ValueWords, Words};

/// Several kills in one fight; no source sends its count (module doc).
pub static MULTI_KILL: EventDef = EventDef {
    id: "multi_kill",
    words: Words { one: "Multi-kill", many: "Multi-kills", title: "multi-kill", hint: None },
    value: Some(ValueWords { pattern: "{n}K", named: &[] }),
    mark: Mark::Diamond,
    clip: ClipDefault::new(true, 12, 4),
    role: Role::Streak { of: "kill", tiers: &[] },
    counts_as: None,
    weight: 40,
};

/// The `ELIMINATED` banner, at the time of the crosshair's kill marker.
pub static KILL: EventDef = EventDef {
    id: "kill",
    words: Words { one: "Kill", many: "Kills", title: "kill", hint: None },
    value: None,
    mark: Mark::Diamond,
    clip: ClipDefault::new(false, 10, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 40,
};

/// The `ASSIST` banner.
pub static ASSIST: EventDef = EventDef {
    id: "assist",
    words: Words { one: "Assist", many: "Assists", title: "assist", hint: None },
    value: None,
    mark: Mark::TriangleUp,
    clip: ClipDefault::new(false, 8, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 6,
};

/// The `REVIVE` banner.
pub static REVIVE: EventDef = EventDef {
    id: "revive",
    words: Words { one: "Revive", many: "Revives", title: "revive", hint: None },
    value: None,
    mark: Mark::Plus,
    clip: ClipDefault::new(false, 8, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 5,
};

/// THE FINALS' kinds in the order its page lists their targets.
pub const EVENTS: &[&EventDef] = &[&MULTI_KILL, &KILL, &ASSIST, &REVIVE];
