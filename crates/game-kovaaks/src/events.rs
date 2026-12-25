//! The event kind KovaaK's declares: a highscore, which the stats-files machinery
//! finds among the stats files the game writes (module `stats`; `bsp_integration::StatsDef`), with
//! its words, its mark, its shipped clip values and its weight (`bsp_model::event`, module
//! `def`).

use bsp_i18n::text;
use bsp_model::event::{ClipDefault, EventDef, Mark, Role, Words};

/// A finished run that beat the best earlier run of its series. Its event carries the
/// run's length as its lead, so its clip shows the whole run: the seconds before count
/// from the run's start (5 s for the countdown), the 6 s after hold the results.
pub static HIGHSCORE: EventDef = EventDef {
    id: "highscore",
    words: Words {
        one: text!("events.highscore.one"),
        many: text!("events.highscore.many"),
        title: text!("events.highscore.title"),
        hint: None,
    },
    value: None,
    mark: Mark::Trophy,
    clip: ClipDefault::new(true, 5, 6),
    role: Role::Moment,
    counts_as: None,
    weight: 4,
};

/// The one kind of KovaaK's.
pub const EVENTS: &[&EventDef] = &[&HIGHSCORE];
