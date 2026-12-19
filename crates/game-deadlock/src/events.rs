//! The event kinds Deadlock declares: what its HUD profiles name (`hud/<code>/`, the
//! badges' words), each kind with its words, its mark, its shipped clip values and its weight
//! (`bsp_model::event`, module `def`).
//!
//! - **The multi-kill is a streak of kills that is only declared**: each kill has a badge of its
//!   own and the HUD shows no count the profile reads, so no source sends one. The trigger
//!   policy counts a fight's kills itself, and the target goes by the least kills of a fight.
//! - **No headshot:** the badge's word is the same for every kill.
//! - **Kill and Multi-kill ship on, Assist off.** Events while the player is dead and
//!   spectating are not counted: the dead state holds them back for both kinds.
//!   Profile version 2 reads each badge's disc and word;
//!   on held-out footage the kills meet our DT-06 targets (precision 100 %, recall 96.7 %) and
//!   the assists miss recall (92.1 %): badges that show while the player is dead are not counted
//!   (`docs/games.md`, Deadlock).

use bsp_model::event::{ClipDefault, EventDef, Mark, Role, ValueWords, Words};

/// Several kills in one fight; no source sends its count; it ships on (module doc).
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

/// The `KILL` badge: the player's own kill of an enemy hero.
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

/// The `ASSIST` badge.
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

/// Deadlock's kinds in the order its page lists their targets.
pub const EVENTS: &[&EventDef] = &[&MULTI_KILL, &KILL, &ASSIST];
