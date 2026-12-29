//! The event kinds Apex Legends declares: what its HUD profiles name (`game/hud/<code>/`, the
//! notice under the crosshair), each kind with its words, its mark, its shipped clip values and
//! its weight (`bsp_model::event`, module `def`).
//!
//! - **A knock is a kind of its own, not a kill.** In the battle royale modes an enemy first goes
//!   down (`KNOCKED DOWN`) and is eliminated later, by the player or a teammate (`ELIMINATED`), or
//!   at once with a whole squad down. The game credits the kill to the player who knocked, so the
//!   knock is the player's frag; the elimination is a second moment of the same enemy. Counting
//!   both as kills would count one enemy twice, so neither counts as the other. The trigger
//!   policy groups a fight's events into one clip, so a knock and the same enemy's
//!   elimination seconds later are one clip whichever of the two kinds is switched on.
//! - **No multi-kill streak.** A streak counts one kind; knocks miss the modes without a knocked
//!   state (Team Deathmatch, Gun Run) and eliminations miss the knocks a teammate finishes, so
//!   neither count is the game's. Every knock and elimination makes its own target, grouped per
//!   fight.
//! - **What ships on** follows the held-out numbers of the profile's version 2 (DT-06;
//!   `docs/games.md`, Apex Legends): the knock and the elimination, which met both targets there;
//!   the squad wipe and the assist missed recall and ship off, for the user to switch on in the
//!   game's page.

use bsp_i18n::text;
use bsp_model::event::{ClipDefault, EventDef, Mark, Role, Words};

/// The player knocked an enemy down: `KNOCKED DOWN` and the enemy's name.
pub static KNOCK: EventDef = EventDef {
    id: "knock",
    words: Words {
        one: text!("events.knock.one"),
        many: text!("events.knock.many"),
        title: text!("events.knock.title"),
        hint: None,
    },
    value: None,
    mark: Mark::Diamond,
    clip: ClipDefault::new(true, 10, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 40,
};

/// The player eliminated an enemy: the skull and `ELIMINATED`, Control's `KILLED` or the kill
/// leader's `ELIMINATED KILL LEADER,`, and the enemy's name.
pub static KILL: EventDef = EventDef {
    id: "kill",
    words: Words {
        one: text!("events.kill.one"),
        many: text!("events.kill.many"),
        title: text!("events.kill.title"),
        hint: None,
    },
    value: None,
    mark: Mark::Cross,
    clip: ClipDefault::new(true, 10, 3),
    role: Role::Moment,
    counts_as: None,
    weight: 40,
};

/// The player's squad wiped out a whole enemy squad: `SQUAD WIPE` and the squad's names below.
pub static SQUAD_WIPE: EventDef = EventDef {
    id: "squad_wipe",
    words: Words {
        one: text!("events.squad_wipe.one"),
        many: text!("events.squad_wipe.many"),
        title: text!("events.squad_wipe.title"),
        hint: None,
    },
    value: None,
    mark: Mark::Trophy,
    clip: ClipDefault::new(false, 10, 4),
    role: Role::Moment,
    counts_as: None,
    weight: 8,
};

/// The player helped a teammate's knock or elimination: `ASSIST,` before the game's words and
/// the enemy's name in white.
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

/// Apex Legends' kinds in the order its page lists their targets.
pub const EVENTS: &[&EventDef] = &[&KNOCK, &KILL, &SQUAD_WIPE, &ASSIST];
