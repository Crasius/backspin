//! A collection's saved filter: a query over the facts the library index already holds for every
//! clip (its sidecar, its file name and where it is), so evaluating it reads no file.
//!
//! - **Fields** combine with "and"; a field with several values matches when any value does
//!   ("or"), except the tags' "all of". A field left empty does not narrow.
//! - **What a field reads.** The game by id; the event kinds by the clip's own kinds,
//!   counted as the clip's title counts them (`crate::clip::tally`: a headshot is a kill too, a
//!   streak's count adds kills), each with a least count; the tags in their one spelling; how
//!   the clip was saved; the star; the facets of its session (any value of one kind, every kind
//!   named); the time it was created, between two instants or in the last N days; its length;
//!   a text inside its title, without case; where it is ([`PlaceKind`]).
//! - **Kept in the definitions file.** A field this build does not know is ignored when the file
//!   loads, as every reader here ignores unknown fields, so a filter of a newer build matches
//!   more clips here, never fewer.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::eval::ClipFacts;
use crate::clip::kinds;
use crate::clip::tags::normalize_tag;
use crate::clip::{ClipKind, Facet, FacetKind, PlaceKind};
use crate::game::GameId;
use crate::time::{TimeSpan, WallTime};

/// Milliseconds of one day, for "the last N days".
const DAY_MS: i64 = 86_400_000;

/// A collection's saved query (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipFilter {
    /// Any of these games.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<GameId>,
    /// Any of these events, each at least its count.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<EventRule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<TagRule>,
    /// Saved in any of these ways (auto, manual, a recording, an edit).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub saved_as: Vec<ClipKind>,
    /// Only the starred clips (`true`) or only the others (`false`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favourite: Option<bool>,
    /// Per kind named, any of its values.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub facets: Vec<Facet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<DateRule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<SpanRule>,
    /// A text inside the clip's title, without case.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// In any of these places.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<PlaceKind>,
}

/// An event kind and its least count in a clip: "at least 3 kills".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRule {
    /// The id of the kind (`kill`, `headshot`, `round_win`).
    pub kind: String,
    /// At least this many; 0 reads as 1.
    #[serde(default = "one")]
    pub at_least: u32,
}

const fn one() -> u32 {
    1
}

/// Tags a clip must hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagRule {
    AnyOf(Vec<String>),
    AllOf(Vec<String>),
}

impl TagRule {
    fn tags(&self) -> &[String] {
        match self {
            Self::AnyOf(tags) | Self::AllOf(tags) => tags,
        }
    }
}

/// When a clip was created.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateRule {
    /// From `from` on and before `until`; a missing end is open. The UI turns local days into
    /// these instants.
    Between { from: Option<WallTime>, until: Option<WallTime> },
    /// In the last N days before the moment of the evaluation.
    LastDays(u32),
}

/// A clip's length, both ends included; a missing end is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpanRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<TimeSpan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<TimeSpan>,
}

impl ClipFilter {
    /// Whether no field narrows: such a filter would match every clip.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The filter as it is kept: tags in their one spelling, the title text trimmed and lower
    /// case, every list without repeats, and a field left with nothing in it empty.
    #[must_use]
    pub fn cleaned(mut self) -> Self {
        dedup(&mut self.games);
        dedup(&mut self.saved_as);
        dedup(&mut self.places);
        dedup(&mut self.facets);
        self.events.retain(|rule| !rule.kind.is_empty());
        self.tags = self.tags.and_then(|rule| {
            let mut tags: Vec<String> =
                rule.tags().iter().filter_map(|t| normalize_tag(t)).collect();
            dedup(&mut tags);
            let rule = match rule {
                TagRule::AnyOf(_) => TagRule::AnyOf(tags),
                TagRule::AllOf(_) => TagRule::AllOf(tags),
            };
            (!rule.tags().is_empty()).then_some(rule)
        });
        self.title = self.title.map(|text| text.trim().to_lowercase()).filter(|t| !t.is_empty());
        self.duration = self.duration.filter(|span| *span != SpanRule::default());
        self
    }

    /// Whether `clip` passes every field (module doc); `now` ends "the last N days".
    pub fn matches(&self, clip: &ClipFacts<'_>, now: WallTime) -> bool {
        let sidecar = clip.sidecar;
        (self.games.is_empty() || self.games.contains(&sidecar.game))
            && (self.saved_as.is_empty() || self.saved_as.contains(&sidecar.kind))
            && self.favourite.is_none_or(|wanted| wanted == sidecar.favourite)
            && (self.places.is_empty() || clip.place.is_some_and(|at| self.places.contains(&at)))
            && self.tags.as_ref().is_none_or(|rule| tags_match(rule, &sidecar.tags))
            && self.created.is_none_or(|rule| date_matches(rule, sidecar.created, now))
            && self.duration.is_none_or(|rule| span_matches(rule, sidecar.duration))
            && self.title.as_ref().is_none_or(|text| clip.title.contains(text.as_str()))
            && facets_match(&self.facets, clip.sidecar, clip.video_path)
            && (self.events.is_empty() || self.events.iter().any(|rule| events_match(rule, clip)))
    }
}

fn dedup<T: PartialEq>(list: &mut Vec<T>) {
    let mut kept: Vec<T> = Vec::with_capacity(list.len());
    for item in list.drain(..) {
        if !kept.contains(&item) {
            kept.push(item);
        }
    }
    *list = kept;
}

fn tags_match(rule: &TagRule, held: &[String]) -> bool {
    match rule {
        TagRule::AnyOf(tags) => tags.iter().any(|tag| held.contains(tag)),
        TagRule::AllOf(tags) => tags.iter().all(|tag| held.contains(tag)),
    }
}

fn date_matches(rule: DateRule, created: WallTime, now: WallTime) -> bool {
    match rule {
        DateRule::Between { from, until } => {
            from.is_none_or(|from| created >= from) && until.is_none_or(|until| created < until)
        }
        DateRule::LastDays(days) => {
            let span = i64::from(days).saturating_mul(DAY_MS);
            created.as_unix_millis() >= now.as_unix_millis().saturating_sub(span)
        }
    }
}

fn span_matches(rule: SpanRule, length: TimeSpan) -> bool {
    rule.min.is_none_or(|min| length >= min) && rule.max.is_none_or(|max| length <= max)
}

/// Every kind the rule names holds one of its values in the clip.
fn facets_match(wanted: &[Facet], sidecar: &crate::clip::Sidecar, video_path: &Path) -> bool {
    FacetKind::ALL.into_iter().all(|kind| {
        let mut values = wanted.iter().filter(|facet| facet.kind == kind).peekable();
        values.peek().is_none() || {
            let held = sidecar.facet(kind, video_path);
            values.any(|facet| held == Some(facet.value.as_str()))
        }
    })
}

/// The clip holds at least the rule's count of its kind, counted as its title counts; a kind
/// the clip does not describe counts its markers of that id.
fn events_match(rule: &EventRule, clip: &ClipFacts<'_>) -> bool {
    let sidecar = clip.sidecar;
    let bare = || {
        let held = sidecar.markers.iter().filter(|marker| marker.kind == rule.kind).count();
        u32::try_from(held).unwrap_or(u32::MAX)
    };
    let described = kinds::find(&sidecar.kinds, &rule.kind);
    let count = described.map_or_else(bare, |kind| clip.tally().count(kind));
    count >= rule.at_least.max(1)
}
