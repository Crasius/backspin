//! Sidecars from before a clip's markers described themselves (versions 1 to 5): the one
//! table of the kinds those files name, and the shapes their markers and labels have.
//!
//! - **Keyed on the files' own words.** Up to version 5 a marker was the flattened event enum:
//!   a `kind` tag and, for four kinds, a field of its own (`headshot`, `count`, `against`,
//!   `run`). The table and the readers here know those tags and fields as text, never as an
//!   event type, so they outlive the enum; no event is ever made from them.
//! - **The table** ([`kind`]) holds the twelve kinds with the words, the weights and the looks
//!   they had when version 6 came: reading an older file fills its `kinds` from here
//!   (`super::kinds`, Files without entries), so its cards, titles, marks and filters stay as
//!   they were. `clutch` is in it although no source ever emitted one; a file that holds one
//!   still reads.
//! - **A marker is known by its own shape, never by its file's version** ([`RawMarker`]): an
//!   add-on's raw patch raises a file's version and rewrites nothing else, so a file of any
//!   version may hold markers of either shape. The old fields fold into the id, the value and
//!   the lead: a `kill` with `headshot` is a `headshot`, `count` and `against` are the value,
//!   `run` is the lead.
//! - **A one-tap is one marker**: the files up to version 5 hold a one-tap beside its headshot
//!   kill, at the same time. Read, that headshot kill of the old shape goes and the one-tap stays
//!   ([`fold_one_taps`]).
//! - **The Scenario facet** of a clip from before the facets is read from a highscore's title
//!   (`super::facets`): [`HIGHSCORE`] is the id that names such a clip.

use bsp_i18n::{Text, text};
use serde::Deserialize;

use super::Label;
use super::kinds::{MarkerKind, NamedValue, ValueText};
use super::marker::ClipMarker;
use crate::event::{BOOKMARK, Confidence, EventSource, Mark, ValueWords, Words};
use crate::time::TimeSpan;

/// The id of a highscore (module doc, The Scenario facet).
pub(super) const HIGHSCORE: &str = "highscore";
const KILL: &str = "kill";
const HEADSHOT: &str = "headshot";
const ONE_TAP: &str = "one_tap";
/// The id of the kill streak, which a library filter kept by its count alone.
pub(super) const MULTI_KILL: &str = "multi_kill";

/// One kind of the table (module doc).
struct Old {
    id: &'static str,
    words: Words,
    value: Option<ValueWords>,
    mark: Mark,
    counts_as: &'static [&'static str],
    weight: u8,
    streak_of: Option<&'static str>,
}

impl Old {
    const fn plain(id: &'static str, words: Words, mark: Mark, weight: u8) -> Self {
        Self { id, words, value: None, mark, counts_as: &[], weight, streak_of: None }
    }

    fn entry(&self) -> MarkerKind {
        let word = |text: Text| text.source().to_owned();
        let named = |&(value, name): &(u32, Text)| NamedValue { value, name: word(name) };
        MarkerKind {
            id: self.id.to_owned(),
            one: word(self.words.one),
            many: word(self.words.many),
            title: word(self.words.title),
            value: self.value.map(|value| ValueText {
                pattern: word(value.pattern),
                named: value.named.iter().map(named).collect(),
            }),
            mark: self.mark,
            counts_as: self.counts_as.iter().map(|&id| id.to_owned()).collect(),
            weight: self.weight,
            streak_of: self.streak_of.map(str::to_owned),
        }
    }
}

/// The twelve kinds (module doc, The table). The weights are those the shipped games declare
/// for the same ids (`crate::event`'s definitions, Weights); the clutch's 45 puts it ahead of a
/// kill in a title, where it stood.
static TABLE: [Old; 12] = [
    Old::plain(
        KILL,
        Words {
            one: text!("kinds.kill.one"),
            many: text!("kinds.kill.many"),
            title: text!("kinds.kill.title"),
            hint: None,
        },
        Mark::Diamond,
        40,
    ),
    Old {
        counts_as: &[KILL],
        ..Old::plain(
            HEADSHOT,
            Words {
                one: text!("kinds.headshot.one"),
                many: text!("kinds.headshot.many"),
                title: text!("kinds.headshot.title"),
                hint: None,
            },
            Mark::RingWithDot,
            42,
        )
    },
    Old {
        counts_as: &[HEADSHOT, KILL],
        ..Old::plain(
            ONE_TAP,
            Words {
                one: text!("kinds.one_tap.one"),
                many: text!("kinds.one_tap.many"),
                title: text!("kinds.one_tap.title"),
                hint: None,
            },
            Mark::Bullet,
            44,
        )
    },
    Old::plain(
        "assist",
        Words {
            one: text!("kinds.assist.one"),
            many: text!("kinds.assist.many"),
            title: text!("kinds.assist.title"),
            hint: None,
        },
        Mark::TriangleUp,
        6,
    ),
    Old::plain(
        "revive",
        Words {
            one: text!("kinds.revive.one"),
            many: text!("kinds.revive.many"),
            title: text!("kinds.revive.title"),
            hint: None,
        },
        Mark::Plus,
        5,
    ),
    Old::plain(
        "death",
        Words {
            one: text!("kinds.death.one"),
            many: text!("kinds.death.many"),
            title: text!("kinds.death.title"),
            hint: None,
        },
        Mark::Cross,
        0,
    ),
    Old {
        value: Some(ValueWords {
            pattern: text!("kinds.multi_kill.count"),
            named: &[(5, text!("kinds.multi_kill.ace"))],
        }),
        streak_of: Some(KILL),
        ..Old::plain(
            MULTI_KILL,
            Words {
                one: text!("kinds.multi_kill.one"),
                many: text!("kinds.multi_kill.many"),
                title: text!("kinds.multi_kill.title"),
                hint: None,
            },
            Mark::Diamond,
            40,
        )
    },
    Old {
        value: Some(ValueWords { pattern: text!("kinds.clutch.against"), named: &[] }),
        ..Old::plain(
            "clutch",
            Words {
                one: text!("kinds.clutch.one"),
                many: text!("kinds.clutch.many"),
                title: text!("kinds.clutch.title"),
                hint: None,
            },
            Mark::Square,
            45,
        )
    },
    Old::plain(
        "round_win",
        Words {
            one: text!("kinds.round_win.one"),
            many: text!("kinds.round_win.many"),
            title: text!("kinds.round_win.title"),
            hint: None,
        },
        Mark::Square,
        2,
    ),
    Old::plain(
        "match_win",
        Words {
            one: text!("kinds.match_win.one"),
            many: text!("kinds.match_win.many"),
            title: text!("kinds.match_win.title"),
            hint: None,
        },
        Mark::Square,
        3,
    ),
    Old::plain(
        HIGHSCORE,
        Words {
            one: text!("kinds.highscore.one"),
            many: text!("kinds.highscore.many"),
            title: text!("kinds.highscore.title"),
            hint: None,
        },
        Mark::Trophy,
        4,
    ),
    Old::plain(BOOKMARK.id, BOOKMARK.words, Mark::Ribbon, 1),
];

/// The table's entry of `id`.
pub(super) fn kind(id: &str) -> Option<MarkerKind> {
    TABLE.iter().find(|old| old.id == id).map(Old::entry)
}

/// The words of the table's entry of `id`, in every language.
pub(super) fn words(id: &str) -> Option<(Words, Option<ValueWords>)> {
    TABLE.iter().find(|old| old.id == id).map(|old| (old.words, old.value))
}

/// Every entry of the table.
#[cfg(test)]
pub(super) fn kinds() -> impl Iterator<Item = MarkerKind> {
    TABLE.iter().map(Old::entry)
}

/// The ids of the table's streaks over the kind `id`.
pub(super) fn streaks_of(id: &str) -> impl Iterator<Item = &'static str> {
    TABLE.iter().filter(move |old| old.streak_of == Some(id)).map(|old| old.id)
}

/// A marker as a file holds it, in either shape (module doc).
#[derive(Deserialize)]
pub(super) struct RawMarker {
    kind: String,
    #[serde(default)]
    value: u32,
    #[serde(default)]
    lead: TimeSpan,
    at: TimeSpan,
    source: EventSource,
    confidence: Confidence,
    #[serde(default)]
    label: Option<String>,
    /// The old shape's fields: of a `kill`, a `multi_kill`, a `clutch` and a `highscore`.
    #[serde(default)]
    headshot: bool,
    #[serde(default)]
    count: Option<u32>,
    #[serde(default)]
    against: Option<u32>,
    #[serde(default)]
    run: Option<TimeSpan>,
}

impl RawMarker {
    /// Whether this is a headshot kill of the old shape, which a one-tap came beside.
    fn is_old_headshot(&self) -> bool {
        self.kind == KILL && self.headshot
    }

    /// The marker, its old fields folded in (module doc).
    pub(super) fn into_marker(self) -> ClipMarker {
        let value =
            if self.value > 0 { self.value } else { self.count.or(self.against).unwrap_or(0) };
        let lead =
            if self.lead > TimeSpan::ZERO { self.lead } else { self.run.unwrap_or_default() };
        ClipMarker {
            kind: id_of(self.kind, self.headshot),
            value,
            lead: lead.max(TimeSpan::ZERO),
            at: self.at,
            source: self.source,
            confidence: self.confidence,
            label: self.label,
        }
    }
}

/// The id of a marker or label whose file says `kind` and `headshot`.
fn id_of(kind: String, headshot: bool) -> String {
    if kind == KILL && headshot { HEADSHOT.to_owned() } else { kind }
}

/// The markers of a file's list (module doc, A one-tap is one marker).
pub(super) fn markers(raw: Vec<RawMarker>) -> Vec<ClipMarker> {
    let pairs: Vec<bool> = raw.iter().map(RawMarker::is_old_headshot).collect();
    let mut markers: Vec<ClipMarker> = raw.into_iter().map(RawMarker::into_marker).collect();
    fold_one_taps(&mut markers, |place| pairs.get(place).copied().unwrap_or(false));
    markers
}

/// Removes, for each one-tap of `markers`, one headshot at its time for which `is_its_kill`
/// (given the headshot's place) holds: the kill the one-tap came beside.
pub(super) fn fold_one_taps(markers: &mut Vec<ClipMarker>, is_its_kill: impl Fn(usize) -> bool) {
    let mut gone = vec![false; markers.len()];
    for tap in markers.iter().filter(|marker| marker.kind == ONE_TAP) {
        let pair = (0..markers.len()).find(|&place| {
            let headshot = markers.get(place).is_some_and(|m| m.kind == HEADSHOT && m.at == tap.at);
            headshot && !gone.get(place).copied().unwrap_or(true) && is_its_kill(place)
        });
        if let Some(slot) = pair.and_then(|place| gone.get_mut(place)) {
            *slot = true;
        }
    }
    let mut gone = gone.into_iter();
    markers.retain(|_| !gone.next().unwrap_or(false));
}

/// A label as a file holds it: [`Label`], whose missed event was the flattened enum up to
/// version 5.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", tag = "verdict")]
pub(super) enum RawLabel {
    Correct {
        at: TimeSpan,
    },
    Wrong {
        at: TimeSpan,
    },
    Missed {
        at: TimeSpan,
        kind: String,
        #[serde(default)]
        headshot: bool,
    },
    Deleted,
    Kept,
}

impl From<RawLabel> for Label {
    fn from(raw: RawLabel) -> Self {
        match raw {
            RawLabel::Correct { at } => Self::Correct { at },
            RawLabel::Wrong { at } => Self::Wrong { at },
            RawLabel::Missed { at, kind, headshot } => {
                Self::Missed { at, kind: id_of(kind, headshot) }
            }
            RawLabel::Deleted => Self::Deleted,
            RawLabel::Kept => Self::Kept,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the build before version 6 showed for each kind: its label, the outline and colour
    /// of its marker (a multi-kill a kill's, a clutch and a match a round's), and the kinds a
    /// filter found it by. An older clip keeps all three.
    #[test]
    fn the_twelve_old_kinds_keep_their_words_their_marks_and_what_they_count_as() {
        let none: &[&str] = &[];
        let table = [
            ("kill", "Kill", "Kills", Mark::Diamond, none),
            ("headshot", "Headshot", "Headshots", Mark::RingWithDot, &["kill"][..]),
            ("one_tap", "One-tap", "One-taps", Mark::Bullet, &["headshot", "kill"][..]),
            ("assist", "Assist", "Assists", Mark::TriangleUp, none),
            ("revive", "Revive", "Revives", Mark::Plus, none),
            ("death", "Death", "Deaths", Mark::Cross, none),
            ("multi_kill", "Multi-kill", "Multi-kills", Mark::Diamond, none),
            ("clutch", "Clutch", "Clutches", Mark::Square, none),
            ("round_win", "Round won", "Round wins", Mark::Square, none),
            ("match_win", "Match won", "Match wins", Mark::Square, none),
            ("highscore", "Highscore", "Highscores", Mark::Trophy, none),
            ("bookmark", "Bookmark", "Bookmarks", Mark::Ribbon, none),
        ];
        assert_eq!(kinds().count(), table.len(), "no kind beside the table's");
        for (id, one, many, mark, counts_as) in table {
            let entry = kind(id).unwrap_or_else(|| panic!("{id} has an entry"));
            assert_eq!((entry.one.as_str(), entry.many.as_str()), (one, many), "{id}");
            assert_eq!(entry.mark, mark, "{id}");
            assert_eq!(entry.counts_as, counts_as, "{id}");
            let is_streak = id == "multi_kill";
            assert_eq!(entry.streak_of.as_deref(), is_streak.then_some("kill"), "{id}");
        }
        assert!(kind("capture").is_none(), "an id no older file names");
        let death = kind("death").map(|entry| entry.weight);
        assert_eq!(death, Some(0), "a death never names a clip");
    }
}
