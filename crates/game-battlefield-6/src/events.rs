//! The event kinds Battlefield 6 declares: what its HUD profiles name (`game/hud/<code>/`,
//! the score tags), each kind with its words, its mark, its shipped clip values and its weight
//! (`bsp_model::event`, module `def`).
//!
//! - **A headshot counts as a kill**: the `HEADSHOT` tag stands for a kill, so with Kills on it
//!   makes a clip and counts toward a fight's multi-kill.
//! - **The multi-kill is a streak of kills that is only declared**: the profile reads a counted
//!   tag (`KILL x2`) as one more kill, not as a count, so no source sends one. The trigger
//!   policy counts a fight's kills itself, and the target goes by the least kills of a fight.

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
    value: Some(ValueWords { pattern: text!("events.multi_kill.count"), named: &[] }),
    mark: Mark::Diamond,
    clip: ClipDefault::new(true, 12, 4),
    role: Role::Streak { of: "kill", tiers: &[] },
    counts_as: None,
    weight: 40,
};

/// The `HEADSHOT` tag: a kill by a headshot.
pub static HEADSHOT: EventDef = EventDef {
    id: "headshot",
    words: Words {
        one: text!("events.headshot.one"),
        many: text!("events.headshot.many"),
        title: text!("events.headshot.title"),
        hint: None,
    },
    value: None,
    mark: Mark::RingWithDot,
    clip: ClipDefault::new(false, 10, 3),
    role: Role::Moment,
    counts_as: Some("kill"),
    weight: 42,
};

/// The `KILL` tag, plain or counted.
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

/// The `DAMAGE ASSIST` tag.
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

/// Battlefield 6's kinds in the order its page lists their targets.
pub const EVENTS: &[&EventDef] = &[&MULTI_KILL, &HEADSHOT, &KILL, &ASSIST];
