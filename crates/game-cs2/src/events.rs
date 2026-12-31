//! The event kinds Counter-Strike 2 declares: what its tracker derives from the game's
//! payloads (module `tracker`), each kind with its words, its mark, its shipped clip values and
//! its weight (`bsp_model::event`, module `def`).
//!
//! - **A headshot counts as a kill, a one-tap as a headshot** and so as a kill: with Kills on,
//!   either makes a clip, and both count toward the round's multi-kill. A kill is one event of
//!   the most specific of the three, never two.
//! - **The multi-kill is a streak of kills with tiers**: CS2 reports rounds, so the user picks
//!   among 2K, 3K, 4K and Ace, five or more counting as Ace, the whole enemy team. It is only
//!   declared: the trigger policy counts a round's kills itself, and no event has this kind.
//! - **A clutch carries how many enemies it was against** (module `clutch`), and none when that
//!   is not known for certain: then it is named without a number. It is on by default, since a
//!   round won alone is a moment worth a clip whatever its kills would make.

use bsp_i18n::text;
use bsp_model::event::{ClipDefault, EventDef, Mark, Role, ValueWords, Words};

/// Two or more kills in one round; no source sends its count (module doc).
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
    role: Role::Streak { of: "kill", tiers: &[2, 3, 4, 5] },
    counts_as: None,
    weight: 40,
};

/// A round won as the last one alive of the player's side; its value is the enemies alive when the
/// player was left alone, 0 when that is not known (module doc).
pub static CLUTCH: EventDef = EventDef {
    id: "clutch",
    words: Words {
        one: text!("events.clutch.one"),
        many: text!("events.clutch.many"),
        title: text!("events.clutch.title"),
        hint: Some(text!("events.clutch.hint")),
    },
    value: Some(ValueWords {
        pattern: text!("events.clutch.against"),
        named: &[(0, text!("events.clutch.one"))],
    }),
    mark: Mark::Trophy,
    clip: ClipDefault::new(true, 6, 4),
    role: Role::Moment,
    counts_as: None,
    weight: 45,
};

/// A kill by a headshot.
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

/// A headshot kill with the first bullet after a pause in the player's firing (module
/// `one_tap`).
pub static ONE_TAP: EventDef = EventDef {
    id: "one_tap",
    words: Words {
        one: text!("events.one_tap.one"),
        many: text!("events.one_tap.many"),
        title: text!("events.one_tap.title"),
        hint: None,
    },
    value: None,
    mark: Mark::Bullet,
    clip: ClipDefault::new(false, 10, 3),
    role: Role::Moment,
    counts_as: Some("headshot"),
    weight: 44,
};

/// A kill without a headshot.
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

/// The player's side won the round.
pub static ROUND_WIN: EventDef = EventDef {
    id: "round_win",
    words: Words {
        one: text!("events.round_win.one"),
        many: text!("events.round_win.many"),
        title: text!("events.round_win.title"),
        hint: None,
    },
    value: None,
    mark: Mark::Square,
    clip: ClipDefault::new(false, 15, 4),
    role: Role::Moment,
    counts_as: None,
    weight: 2,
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

/// Counter-Strike 2's kinds in the order its page lists their targets.
pub const EVENTS: &[&EventDef] =
    &[&MULTI_KILL, &CLUTCH, &HEADSHOT, &ONE_TAP, &KILL, &ROUND_WIN, &MATCH_WIN, &DEATH];
