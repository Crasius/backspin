//! The rules of a collection: which clips it shows by itself, "all clips with an ace in the last
//! 90 days". Rules of different fields must all hold; of the values of one field any is enough,
//! except where the user asked for all of the tags. [`crate::sentence`] says them and changes them.
//!
//! On the disk they have the shape every Backspin gave them, so an earlier one goes on reading
//! them. A field that narrows nothing is not kept ([`Rules::cleaned`]).

use backspin::contract::place::WallFilter;
use backspin::prelude::*;

use crate::tags;

/// See the module.
#[data]
#[derive(Default, Eq)]
#[serde(default)]
pub struct Rules {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<MomentRule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<TagRule>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub saved_as: Vec<SavedAs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favourite: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub facets: Vec<Facet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<Created>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<Length>,
    /// In the title, in small letters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<Kept>,
}

/// At least so many of a kind of moment.
#[data]
#[derive(Eq)]
pub struct MomentRule {
    pub kind: String,
    /// Zero reads as one.
    #[serde(default = "at_least_one")]
    pub at_least: u32,
}

const fn at_least_one() -> u32 {
    1
}

#[data]
#[derive(Eq)]
#[serde(rename_all = "snake_case")]
pub enum TagRule {
    AnyOf(Vec<String>),
    AllOf(Vec<String>),
}

#[data]
#[derive(Copy, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SavedAs {
    Manual,
    Auto,
    Recording,
    Export,
}

/// What the game said of its session: its `mode`, `map` or `scenario`.
#[data]
#[derive(Eq)]
pub struct Facet {
    pub kind: String,
    pub value: String,
}

#[data]
#[derive(Copy, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Created {
    /// From the one on and before the other.
    Between {
        from: Option<Time>,
        until: Option<Time>,
    },
    LastDays(u32),
}

/// In steps of 100 ns, both ends included.
#[data]
#[derive(Copy, Default, Eq)]
pub struct Length {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
}

#[data]
#[derive(Copy, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kept {
    ThisPcOnly,
    AlsoCopied,
    OnlyCopy,
}

const DAY: i64 = mins(24 * 60).0;
const TICKS_IN_A_MILLISECOND: i64 = 10_000;
const TICKS_IN_A_SECOND: f64 = 1e7;

impl Rules {
    /// What the user narrowed the wall by.
    pub fn of_wall(filter: WallFilter) -> Self {
        let place = filter.kept.and_then(|kept| kept_where(kept.is_here, kept.has_copy));
        let facets = filter.session.into_iter().map(|(kind, value)| Facet { kind, value });
        let moment =
            filter.moment.map(|moment| MomentRule { kind: moment.kind, at_least: moment.at_least });
        let rules = Self {
            games: filter.game.into_iter().collect(),
            events: moment.into_iter().collect(),
            tags: filter.tag.map(|tag| TagRule::AnyOf(vec![tag])),
            saved_as: filter.origin.and_then(saved_as).into_iter().collect(),
            favourite: filter.only_favourites.then_some(true),
            facets: facets.collect(),
            places: place.into_iter().collect(),
            ..Self::default()
        };
        rules.cleaned()
    }

    /// Whether they narrow nothing: such rules would show every clip.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// As they are kept: tags in their one spelling, the title trimmed and in small letters, each
    /// value once, and nothing left of a field that narrows nothing.
    #[must_use]
    pub fn cleaned(mut self) -> Self {
        remove_repeats(&mut self.games);
        remove_repeats(&mut self.saved_as);
        remove_repeats(&mut self.places);
        remove_repeats(&mut self.facets);
        self.events.retain(|rule| !rule.kind.is_empty());
        self.tags = self.tags.and_then(TagRule::cleaned);
        self.title =
            self.title.map(|text| text.trim().to_lowercase()).filter(|text| !text.is_empty());
        self.duration = self.duration.filter(|length| *length != Length::default());
        self
    }

    pub fn fits(&self, clip: &Clip, now: Time) -> bool {
        (self.games.is_empty() || self.games.contains(&clip.game))
            && self.saved_as_fits(clip)
            && self.favourite.is_none_or(|wanted| wanted == clip.favourite)
            && self.places_fit(clip)
            && self.tags.as_ref().is_none_or(|rule| rule.fits(&clip.tags))
            && self.created.is_none_or(|rule| rule.fits(saved_at(clip), now))
            && self.duration.is_none_or(|rule| rule.fits(clip.length))
            && self.title.as_ref().is_none_or(|text| clip.title.to_lowercase().contains(text))
            && self.facets_fit(clip)
            && (self.events.is_empty() || self.events.iter().any(|rule| rule.fits(clip)))
    }

    fn saved_as_fits(&self, clip: &Clip) -> bool {
        self.saved_as.is_empty()
            || saved_as(clip.origin).is_some_and(|saved_as| self.saved_as.contains(&saved_as))
    }

    fn places_fit(&self, clip: &Clip) -> bool {
        self.places.is_empty()
            || kept_where(clip.is_here, clip.has_copy)
                .is_some_and(|place| self.places.contains(&place))
    }

    /// Every kind they name has one of its values.
    fn facets_fit(&self, clip: &Clip) -> bool {
        self.facets.iter().all(|asked| {
            let played = clip.session.get(&asked.kind);
            let mut same_kind = self.facets.iter().filter(|facet| facet.kind == asked.kind);
            same_kind.any(|facet| played == Some(&facet.value))
        })
    }
}

impl MomentRule {
    fn fits(&self, clip: &Clip) -> bool {
        count_moments(clip, &self.kind) >= self.at_least.max(1) as usize
    }
}

/// How many moments of `kind` a clip has: those that are it or count as it, or as many as a streak
/// of them says where that is more. A streak itself is none.
fn count_moments(clip: &Clip, kind: &str) -> usize {
    let (streaks, moments): (Vec<&Moment>, Vec<&Moment>) =
        clip.moments.iter().partition(|moment| moment.count > 0);
    let single = moments.iter().filter(|moment| moment.is(kind)).count();
    let longest_streak = streaks
        .iter()
        .filter(|streak| streak.counts_as.first().is_some_and(|counted| counted == kind))
        .map(|streak| streak.count as usize)
        .max();
    single.max(longest_streak.unwrap_or(0))
}

/// When a clip was saved: one made while playing at its end, any other is dated like that.
fn saved_at(clip: &Clip) -> Time {
    match clip.origin {
        Origin::Hotkey | Origin::Auto => clip.ends(),
        _ => clip.created,
    }
}

impl TagRule {
    /// Nothing for no tags.
    pub fn new(tags: Vec<String>, is_all: bool) -> Option<Self> {
        if tags.is_empty() {
            return None;
        }
        Some(if is_all { Self::AllOf(tags) } else { Self::AnyOf(tags) })
    }

    pub fn tags(&self) -> &[String] {
        let (Self::AnyOf(tags) | Self::AllOf(tags)) = self;
        tags
    }

    pub fn asks_all(&self) -> bool {
        matches!(self, Self::AllOf(_))
    }

    /// Each tag once in its one spelling; nothing when no tag is left.
    fn cleaned(self) -> Option<Self> {
        let mut tags: Vec<String> =
            self.tags().iter().filter_map(|tag| tags::normalized(tag)).collect();
        remove_repeats(&mut tags);
        Self::new(tags, self.asks_all())
    }

    fn fits(&self, held: &[String]) -> bool {
        match self {
            Self::AnyOf(tags) => tags.iter().any(|tag| held.contains(tag)),
            Self::AllOf(tags) => tags.iter().all(|tag| held.contains(tag)),
        }
    }
}

impl Created {
    fn fits(self, saved: Time, now: Time) -> bool {
        match self {
            Self::Between { from, until } => {
                from.is_none_or(|from| saved >= from) && until.is_none_or(|until| saved < until)
            }
            Self::LastDays(days) => {
                saved.0 >= now.0.saturating_sub(DAY.saturating_mul(i64::from(days)))
            }
        }
    }
}

impl Length {
    fn fits(self, length: Span) -> bool {
        let ticks = length.0.saturating_mul(TICKS_IN_A_MILLISECOND);
        self.min.is_none_or(|min| ticks >= min) && self.max.is_none_or(|max| ticks <= max)
    }

    /// Its ends in seconds.
    #[expect(clippy::cast_precision_loss, reason = "no clip is 2^52 ticks long")]
    pub fn secs(self) -> [Option<f64>; 2] {
        [self.min, self.max].map(|end| end.map(|ticks| ticks as f64 / TICKS_IN_A_SECOND))
    }
}

fn saved_as(origin: Origin) -> Option<SavedAs> {
    Some(match origin {
        Origin::Hotkey => SavedAs::Manual,
        Origin::Auto => SavedAs::Auto,
        Origin::Recording => SavedAs::Recording,
        Origin::Export => SavedAs::Export,
        Origin::Newer => return None,
    })
}

/// Nothing for a clip that is nowhere whole.
fn kept_where(is_here: bool, has_copy: bool) -> Option<Kept> {
    match (is_here, has_copy) {
        (true, false) => Some(Kept::ThisPcOnly),
        (true, true) => Some(Kept::AlsoCopied),
        (false, true) => Some(Kept::OnlyCopy),
        (false, false) => None,
    }
}

/// Leaves each value once, where it came first.
pub fn remove_repeats<T: PartialEq>(list: &mut Vec<T>) {
    let mut kept: Vec<T> = Vec::with_capacity(list.len());
    for value in list.drain(..) {
        if !kept.contains(&value) {
            kept.push(value);
        }
    }
    *list = kept;
}
