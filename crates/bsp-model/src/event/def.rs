//! Event definitions: what one kind of event is, as its game declares it. A game crate
//! holds one [`EventDef`] per kind it can emit (`crates/game-<id>/src/events.rs`) and lists them
//! in its `Game::events`; the base declares one, the user's hotkey ([`BOOKMARK`]). Everything
//! that handles events reads a definition and names no kind: the trigger policy, the settings,
//! the sidecar markers, clip titles, the library's filter and ranking.
//!
//! - **Plain data.** A definition is a `'static` constant without heap data, so an event can
//!   carry a reference to it across the pipeline's threads without an allocation. A package
//!   brings the same definitions as JSON ([`crate::kept`]).
//! - **Three notions** say how a kind is handled:
//!   - A kind *counts as* another ([`EventDef::counts_as`]): a headshot as a kill, a one-tap as
//!     a headshot and so as a kill ([`EventDef::ancestors`]). It decides which switches a moment
//!     satisfies; the moment stays one event and one marker of its own kind.
//!   - A *streak* ([`Role::Streak`]) counts the moments of one kind in a round or a fight. It
//!     is counted from those moments wherever it is needed and never sent: no event and no
//!     new marker has a streak's kind, so a kill stays the one marker at its time.
//!   - A *value* reads through the kind's [`ValueWords`]: a streak's count as "3K" or "Ace".
//! - **Ids** are the names in settings files and sidecars: lower-case letters, digits and `_`,
//!   1 to 32 characters, unique within a game. `bookmark` is the base's. The `bsp-games` tests
//!   hold every game's declarations to these rules.
//! - **Weights** order a clip's title parts and rank the day's clips, heaviest first; 0 never
//!   names a clip. The scale the shipped games use, our own: a kill 40, a headshot 42 and a
//!   one-tap 44 (a streak weighs what its `of` kind weighs), so that one kill more outranks
//!   better kills while those are fewer than ten one-taps or twenty headshots; at ten and at
//!   twenty the sums tie (10 x 44 = 11 x 40, 20 x 42 = 21 x 40). Everything else stays below 10
//!   (an assist 6, a revive 5, a highscore 4, a match won 3, a round won 2), in the order titles
//!   name them.
//! - **The bookmark is the exception** to the weights' first use: its weight 1 counts it as one
//!   event in the day's ranking, and it names a clip only when the clip holds nothing else. A
//!   kill and a bookmark read "Kill", bookmarks alone "Bookmark".
//! - **The bookmark is a marker only**: it has no target, so no game's rule table
//!   holds it and its clip values are [`ClipDefault::NONE`]; the trigger policy never sees it.

use bsp_i18n::{Text, text};
use serde::{Deserialize, Serialize};

use crate::kept::{self, Str};
use crate::time::TimeSpan;

/// One kind of event (module doc).
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventDef {
    /// Its name in settings files and sidecars (module doc, Ids).
    #[serde(deserialize_with = "kept::text")]
    pub id: Str,
    pub words: Words,
    /// How its value reads; `None` for a kind whose events carry none.
    #[serde(default)]
    pub value: Option<ValueWords>,
    /// Its look on the filmstrip.
    pub mark: Mark,
    /// What its target does until the user changes it.
    pub clip: ClipDefault,
    pub role: Role,
    /// The id of the kind of the same game it counts as (module doc, Three notions).
    #[serde(default, deserialize_with = "kept::maybe_text")]
    pub counts_as: Option<Str>,
    /// Its place in titles and in the day's ranking (module doc, Weights).
    pub weight: u8,
}

impl EventDef {
    /// The kinds it counts as among `events`, the nearest first: a one-tap's are the headshot,
    /// then the kill. It ends at an id `events` does not hold and after as many steps as
    /// `events` has kinds, so a set whose `counts_as` ids form a ring cannot make it loop.
    pub fn ancestors<'a>(&self, events: &'a [&'static Self]) -> Ancestors<'a> {
        Ancestors { events, next: self.counts_as, left: events.len() }
    }
}

/// The kind of `id` among `events`.
pub fn find(events: &[&'static EventDef], id: &str) -> Option<&'static EventDef> {
    events.iter().copied().find(|def| def.id == id)
}

/// The kinds a kind counts as ([`EventDef::ancestors`]).
#[derive(Clone, Debug)]
pub struct Ancestors<'a> {
    events: &'a [&'static EventDef],
    next: Option<&'static str>,
    left: usize,
}

impl Iterator for Ancestors<'_> {
    type Item = &'static EventDef;

    fn next(&mut self) -> Option<Self::Item> {
        self.left = self.left.checked_sub(1)?;
        let def = find(self.events, self.next?)?;
        self.next = def.counts_as;
        Some(def)
    }
}

/// A kind's words, in every language its game brings. A clip's file keeps the English ones
/// (`Text::source`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Words {
    /// One event: the settings row, the marker's label and the log ("Kill", "Round won").
    pub one: Text,
    /// Several: a filter and a sentence ("Kills", "Round wins").
    pub many: Text,
    /// The word inside a clip's title, in lower case where the language writes it so ("kill",
    /// "round won").
    pub title: Text,
    /// The settings row's second line ("You won a round as your team's last player alive"):
    /// only what the label does not say already. `None` for a kind whose label says it all
    /// ("Kill") and for one whose hint the settings build (a streak's from its condition).
    #[serde(default)]
    pub hint: Option<Text>,
}

/// How a value reads: a streak's count as "3K", five as "Ace".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueWords {
    /// The words of a value without a name of its own; `{n}` stands for the value.
    pub pattern: Text,
    /// The values with a name of their own.
    #[serde(default, deserialize_with = "kept::list")]
    pub named: &'static [(u32, Text)],
}

impl ValueWords {
    /// The words of `value`: its own name, else the pattern with the value in it.
    pub fn label(&self, value: u32) -> String {
        match self.named.iter().find(|(named, _)| *named == value) {
            Some((_, name)) => name.get().to_owned(),
            None => self.pattern.get().replace("{n}", &value.to_string()),
        }
    }
}

/// The outline a kind's marker is drawn with. A look, not a kind: two kinds may share one (a
/// round and a match won), and each outline has one colour in the theme. Its `snake_case` names
/// are a stored format: a sidecar marker that describes itself holds one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    Diamond,
    RingWithDot,
    Bullet,
    TriangleUp,
    Plus,
    Ribbon,
    Square,
    Cross,
    Trophy,
    /// No outline of its own: a small plain mark in the secondary text colour.
    Plain,
}

impl Mark {
    /// Its name among the icons an add-on is told (`mark_diamond`), so it can show the same sign.
    pub const fn icon_name(self) -> &'static str {
        match self {
            Self::Diamond => "mark_diamond",
            Self::RingWithDot => "mark_ring_with_dot",
            Self::Bullet => "mark_bullet",
            Self::TriangleUp => "mark_triangle_up",
            Self::Plus => "mark_plus",
            Self::Ribbon => "mark_ribbon",
            Self::Square => "mark_square",
            Self::Cross => "mark_cross",
            Self::Trophy => "mark_trophy",
            Self::Plain => "mark_plain",
        }
    }

    /// The mark of an [`Mark::icon_name`].
    pub fn of_icon(name: &str) -> Option<Self> {
        let all = [
            Self::Diamond,
            Self::RingWithDot,
            Self::Bullet,
            Self::TriangleUp,
            Self::Plus,
            Self::Ribbon,
            Self::Square,
            Self::Cross,
            Self::Trophy,
            Self::Plain,
        ];
        all.into_iter().find(|mark| mark.icon_name() == name)
    }
}

/// What a kind's target does as shipped: whether it makes a clip, and the seconds its clip
/// shows before and after the event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipDefault {
    pub enabled: bool,
    pub pre_roll: TimeSpan,
    pub post_roll: TimeSpan,
}

impl ClipDefault {
    /// The values of a kind without a target: no clip and no seconds (the bookmark's).
    pub const NONE: Self = Self::new(false, 0, 0);

    pub const fn new(enabled: bool, pre_secs: i64, post_secs: i64) -> Self {
        Self {
            enabled,
            pre_roll: TimeSpan::from_secs(pre_secs),
            post_roll: TimeSpan::from_secs(post_secs),
        }
    }
}

/// What a kind's events are (module doc, Three notions).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Something that happened at its time: a kill, a round won, a finished run.
    Moment,
    /// The count of the `of` kind's moments in one round or fight. A game only declares it: the
    /// count is taken from the moments, and no source sends an event of this kind (module doc,
    /// Three notions).
    Streak {
        /// The id of the kind of the same game it counts.
        #[serde(deserialize_with = "kept::text")]
        of: Str,
        /// The counts the user chooses from where the game reports rounds, ascending, the
        /// last one standing for itself and everything above it ("5 or more"); each reads
        /// through the kind's [`ValueWords`]. Empty for a streak that goes by a least count
        /// alone.
        #[serde(default, deserialize_with = "kept::list")]
        tiers: &'static [u32],
    },
}

/// The user's bookmark hotkey: the one kind the base declares, a marker of every game and no
/// target (module doc, The bookmark is a marker only). Its weight ranks it as one event; it
/// names a clip only when the clip holds no other kind (module doc, The bookmark is the
/// exception).
pub static BOOKMARK: EventDef = EventDef {
    id: "bookmark",
    words: Words {
        one: text!("kinds.bookmark.one"),
        many: text!("kinds.bookmark.many"),
        title: text!("kinds.bookmark.title"),
        hint: None,
    },
    value: None,
    mark: Mark::Ribbon,
    clip: ClipDefault::NONE,
    role: Role::Moment,
    counts_as: None,
    weight: 1,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_found_by_the_name_of_its_icon_and_an_icon_of_the_app_is_none() {
        for mark in [Mark::Diamond, Mark::RingWithDot, Mark::Bullet, Mark::TriangleUp, Mark::Plus] {
            assert_eq!(Mark::of_icon(mark.icon_name()), Some(mark));
        }
        for mark in [Mark::Ribbon, Mark::Square, Mark::Cross, Mark::Trophy, Mark::Plain] {
            assert_eq!(Mark::of_icon(mark.icon_name()), Some(mark));
        }
        assert_eq!(Mark::of_icon("trophy"), None);
    }

    const fn kind(id: &'static str, counts_as: Option<&'static str>) -> EventDef {
        EventDef { id, counts_as, ..BLANK }
    }

    const BLANK: EventDef = EventDef {
        id: "",
        words: Words {
            one: Text::plain(""),
            many: Text::plain(""),
            title: Text::plain(""),
            hint: None,
        },
        value: None,
        mark: Mark::Plain,
        clip: ClipDefault::new(false, 0, 0),
        role: Role::Moment,
        counts_as: None,
        weight: 0,
    };

    static KILL: EventDef = kind("kill", None);
    static HEADSHOT: EventDef = kind("headshot", Some("kill"));
    static ONE_TAP: EventDef = kind("one_tap", Some("headshot"));
    static LOST: EventDef = kind("lost", Some("gone"));
    static RING_A: EventDef = kind("ring_a", Some("ring_b"));
    static RING_B: EventDef = kind("ring_b", Some("ring_a"));

    fn ids(def: &EventDef, events: &[&'static EventDef]) -> Vec<&'static str> {
        def.ancestors(events).map(|def| def.id).collect()
    }

    /// The chain a kind counts as, nearest first; an id nobody declares ends it, and a ring of
    /// ids ends after as many steps as there are kinds instead of looping.
    #[test]
    fn a_kind_counts_as_its_whole_chain_and_a_ring_or_a_missing_id_ends_it() {
        let events = [&KILL, &HEADSHOT, &ONE_TAP, &LOST];
        assert_eq!(ids(&ONE_TAP, &events), ["headshot", "kill"]);
        assert_eq!(ids(&HEADSHOT, &events), ["kill"]);
        assert_eq!(ids(&KILL, &events), [""; 0]);
        assert_eq!(ids(&LOST, &events), [""; 0], "the id it names is not declared");
        assert_eq!(ids(&ONE_TAP, &[&ONE_TAP, &KILL]), [""; 0], "the link between is missing");
        assert_eq!(ids(&RING_A, &[&RING_A, &RING_B]), ["ring_b", "ring_a"]);
        assert_eq!(find(&events, "headshot"), Some(&HEADSHOT));
        assert_eq!(find(&events, "ring_a"), None);
    }

    /// The name a mark is stored under. A match, so that a new outline does not compile until
    /// it has one here.
    const fn stored(mark: Mark) -> &'static str {
        match mark {
            Mark::Diamond => "diamond",
            Mark::RingWithDot => "ring_with_dot",
            Mark::Bullet => "bullet",
            Mark::TriangleUp => "triangle_up",
            Mark::Plus => "plus",
            Mark::Ribbon => "ribbon",
            Mark::Square => "square",
            Mark::Cross => "cross",
            Mark::Trophy => "trophy",
            Mark::Plain => "plain",
        }
    }

    /// Every mark is written under its `snake_case` name and read back from it: the names are
    /// part of the sidecar format, so a renamed outline must fail here.
    #[test]
    fn every_mark_is_stored_under_its_snake_case_name() {
        let marks = [
            Mark::Diamond,
            Mark::RingWithDot,
            Mark::Bullet,
            Mark::TriangleUp,
            Mark::Plus,
            Mark::Ribbon,
            Mark::Square,
            Mark::Cross,
            Mark::Trophy,
            Mark::Plain,
        ];
        for mark in marks {
            let json = format!("\"{}\"", stored(mark));
            assert_eq!(serde_json::to_string(&mark).unwrap(), json, "{mark:?}");
            assert_eq!(serde_json::from_str::<Mark>(&json).unwrap(), mark, "{json}");
        }
        assert!(serde_json::from_str::<Mark>("\"RingWithDot\"").is_err(), "no other spelling");
    }

    /// A value reads by its own name where it has one, else through the pattern.
    #[test]
    fn a_value_reads_by_its_name_or_through_the_pattern() {
        const NAMED: &[(u32, Text)] = &[(5, Text::plain("Ace"))];
        let words = ValueWords { pattern: Text::plain("{n}K"), named: NAMED };
        assert_eq!(words.label(3), "3K");
        assert_eq!(words.label(5), "Ace");
        assert_eq!(words.label(12), "12K");
    }
}
