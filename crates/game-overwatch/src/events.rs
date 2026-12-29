//! The event kinds Overwatch declares: what its HUD profiles name (`game/hud/<code>/`, the
//! elimination notice), each kind with its words, its mark, its shipped clip values and its
//! weight (`bsp_model::event`, module `def`).
//!
//! - **An elimination is a kill.** The game shows its notice for every elimination the player
//!   takes part in, final blow or not, and counts them as the scoreboard's eliminations, so the
//!   kind is the base's `kill` under the game's own word.
//! - **The multi-kill is a streak of kills that is only declared**: the game's own callouts
//!   (`DOUBLE KILL`, `TRIPLE KILL`) are not read, so no source sends one. The trigger policy
//!   counts a fight's kills itself, and the target goes by the least kills of a fight.
//! - **Elimination and Multi-kill ship on, Assist off**, as the other HUD games ship them. The
//!   held-out kill numbers (precision 85.5 %, recall 72.6 %) miss our DT-06 targets; the game's
//!   page states them openly (`docs/games.md`, Overwatch, Reliability per kind).

use bsp_i18n::text;
use bsp_model::event::{ClipDefault, EventDef, Mark, Role, ValueWords, Words};

/// Several eliminations in one fight; no source sends its count, and it ships on (module doc).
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

/// The elimination notice: a skull and the eliminated player's name in a box below the
/// crosshair.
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
    clip: ClipDefault::new(true, 10, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 40,
};

/// The assist notice: the game's assist sign, `ASSIST` and the name of the player whose
/// elimination the player helped with by healing, a buff or a debuff.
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

/// Overwatch's kinds in the order its page lists their targets.
pub const EVENTS: &[&EventDef] = &[&MULTI_KILL, &KILL, &ASSIST];
