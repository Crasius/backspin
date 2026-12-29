//! The rules of a collection as one sentence, "Clips from Counter-Strike 2 with an ace in the last
//! 90 days": a quiet lead and a value for each field, and the small changes of a value.
//!
//! - **A field left with nothing is gone**, so no rule narrows nothing.
//! - **The words come from the library**: a game by the name its newest clip has, a moment by the
//!   words the clips' own kinds have. A kind no clip describes reads as its id.
//! - **What only a saved filter or a newer Backspin sets** (the session, the length, the title, a
//!   range of dates) is said and can be taken away; there is no list to pick it from.

use backspin::prelude::*;
use backspin::words::{Value, inside};

use crate::index::Index;
use crate::rules::{Created, Facet, Kept, MomentRule, Rules, SavedAs, TagRule};

/// The choices "in the last N days" offers.
pub const LAST_DAYS: [u32; 4] = [7, 30, 90, 365];

/// One part of the sentence: one field of the rules.
#[data]
#[derive(Copy, Eq)]
pub enum Part {
    Games,
    Moments,
    Tags,
    SavedAs,
    Favourite,
    Created,
    Places,
    Facets,
    Duration,
    Title,
}

impl Part {
    /// In the order of the sentence.
    const ALL: [Self; 10] = [
        Self::Games,
        Self::Moments,
        Self::Tags,
        Self::SavedAs,
        Self::Favourite,
        Self::Created,
        Self::Places,
        Self::Facets,
        Self::Duration,
        Self::Title,
    ];

    /// Those with a list to pick from.
    pub const PICKED: [Self; 7] = [
        Self::Games,
        Self::Moments,
        Self::Tags,
        Self::SavedAs,
        Self::Favourite,
        Self::Created,
        Self::Places,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Games => t!("rule.name.games"),
            Self::Moments => t!("rule.name.moments"),
            Self::Tags => t!("rule.name.tags"),
            Self::SavedAs => t!("rule.name.saved_as"),
            Self::Favourite => t!("rule.name.favourite"),
            Self::Created => t!("rule.name.created"),
            Self::Places => t!("rule.name.places"),
            Self::Facets => t!("rule.name.facets"),
            Self::Duration => t!("rule.name.duration"),
            Self::Title => t!("rule.name.title"),
        }
    }

    /// The words before its value.
    pub fn lead(self) -> &'static str {
        match self {
            Self::Games => t!("rule.lead.games"),
            Self::Moments => t!("rule.lead.moments"),
            Self::Tags => t!("rule.lead.tags"),
            Self::SavedAs => t!("rule.lead.saved_as"),
            Self::Favourite => t!("rule.lead.favourite"),
            Self::Created => t!("rule.lead.created"),
            Self::Places => t!("rule.lead.places"),
            Self::Facets => t!("rule.lead.facets"),
            Self::Duration => t!("rule.lead.duration"),
            Self::Title => t!("rule.lead.title"),
        }
    }

    /// Its name in a handler.
    pub fn key(self) -> String {
        format!("{self:?}")
    }

    pub fn read(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|part| part.key() == key)
    }

    pub fn is_set(self, rules: &Rules) -> bool {
        match self {
            Self::Games => !rules.games.is_empty(),
            Self::Moments => !rules.events.is_empty(),
            Self::Tags => rules.tags.is_some(),
            Self::SavedAs => !rules.saved_as.is_empty(),
            Self::Favourite => rules.favourite.is_some(),
            Self::Created => rules.created.is_some(),
            Self::Places => !rules.places.is_empty(),
            Self::Facets => !rules.facets.is_empty(),
            Self::Duration => rules.duration.is_some(),
            Self::Title => rules.title.is_some(),
        }
    }

    /// The parts `rules` set.
    pub fn of(rules: &Rules) -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().filter(|part| part.is_set(rules))
    }

    pub fn clear(self, rules: &mut Rules) {
        match self {
            Self::Games => rules.games.clear(),
            Self::Moments => rules.events.clear(),
            Self::Tags => rules.tags = None,
            Self::SavedAs => rules.saved_as.clear(),
            Self::Favourite => rules.favourite = None,
            Self::Created => rules.created = None,
            Self::Places => rules.places.clear(),
            Self::Facets => rules.facets.clear(),
            Self::Duration => rules.duration = None,
            Self::Title => rules.title = None,
        }
    }

    /// Starts it with the first value the library offers; nothing where it offers none.
    pub fn start(self, rules: &mut Rules, index: &Index) {
        match self {
            Self::Games => rules.games.extend(index.games.first().map(|(id, _)| id.clone())),
            Self::Moments => {
                let first = index.kinds().next();
                rules
                    .events
                    .extend(first.map(|own| MomentRule { kind: own.id.clone(), at_least: 1 }));
            }
            Self::Tags => {
                rules.tags = index.tags.first().map(|tag| TagRule::AnyOf(vec![tag.clone()]));
            }
            Self::SavedAs => rules.saved_as.push(SavedAs::Manual),
            Self::Favourite => rules.favourite = Some(true),
            Self::Created => rules.created = Some(Created::LastDays(30)),
            Self::Places => rules.places.push(Kept::ThisPcOnly),
            Self::Facets | Self::Duration | Self::Title => {}
        }
    }

    /// Its value in the sentence.
    pub fn value(self, rules: &Rules, index: &Index) -> String {
        match self {
            Self::Games => any_of(rules.games.iter().map(|game| game_name(index, game))),
            Self::Moments => any_of(rules.events.iter().map(|rule| moment(index, rule))),
            Self::Tags => match &rules.tags {
                Some(TagRule::AnyOf(tags)) => any_of(tags.iter().cloned()),
                Some(TagRule::AllOf(tags)) => {
                    let all = tags.iter().cloned();
                    all.reduce(|left, right| t!("list.and", left, right)).unwrap_or_default()
                }
                None => String::new(),
            },
            Self::SavedAs => any_of(rules.saved_as.iter().map(|own| own.inside().to_owned())),
            Self::Favourite if rules.favourite == Some(false) => t!("rule.not_starred").to_owned(),
            Self::Favourite => t!("rule.starred").to_owned(),
            Self::Created => match rules.created {
                Some(Created::LastDays(days)) => t!("rule.last_days", days),
                Some(Created::Between { .. }) => t!("rule.set_dates").to_owned(),
                None => String::new(),
            },
            Self::Places => any_of(rules.places.iter().map(|own| own.inside().to_owned())),
            Self::Facets => {
                let said = |own: &Facet| index.said(&own.kind, &own.value).to_owned();
                any_of(rules.facets.iter().map(said))
            }
            Self::Duration => length(rules),
            Self::Title => {
                rules.title.as_ref().map(|title| t!("rule.quoted", title)).unwrap_or_default()
            }
        }
    }
}

fn game_name(index: &Index, game: &str) -> String {
    let own = index.games.iter().find(|(id, _)| id == game);
    own.map_or(game, |(_, name)| name).to_owned()
}

/// `an ace`, `3 kills`
fn moment(index: &Index, rule: &MomentRule) -> String {
    let (one, many) = match index.kind(&rule.kind) {
        Some(own) => (inside(&own.one), inside(&own.many)),
        None => (rule.kind.clone(), rule.kind.clone()),
    };
    if rule.at_least > 1 {
        return format!("{} {many}", rule.at_least);
    }
    let has_vowel = one.starts_with(['a', 'e', 'i', 'o', 'u']);
    t!("rule.one", article = if has_vowel { "an" } else { "a" }, kind = one)
}

/// `a, b or c` as every language joins two at a time.
fn any_of(all: impl Iterator<Item = String>) -> String {
    all.reduce(|left, right| t!("list.or", left, right)).unwrap_or_default()
}

fn length(rules: &Rules) -> String {
    let secs = |secs: f64| t!("rule.seconds", seconds = Value::decimal(secs, 0));
    match rules.duration.map(crate::rules::Length::secs) {
        Some([Some(least), Some(most)]) => {
            t!("rule.between", least = secs(least), most = secs(most))
        }
        Some([Some(least), None]) => t!("rule.at_least", least = secs(least)),
        Some([None, Some(most)]) => t!("rule.at_most", most = secs(most)),
        Some([None, None]) | None => String::new(),
    }
}

impl SavedAs {
    pub const ALL: [Self; 4] = [Self::Manual, Self::Auto, Self::Recording, Self::Export];

    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => t!("clip.manual"),
            Self::Auto => t!("clip.auto"),
            Self::Recording => t!("clip.recording"),
            Self::Export => t!("clip.export"),
        }
    }

    /// In the sentence.
    fn inside(self) -> &'static str {
        match self {
            Self::Manual => t!("rule.kind.manual"),
            Self::Auto => t!("rule.kind.auto"),
            Self::Recording => t!("rule.kind.recording"),
            Self::Export => t!("rule.kind.edit"),
        }
    }
}

impl Kept {
    pub const ALL: [Self; 3] = [Self::ThisPcOnly, Self::AlsoCopied, Self::OnlyCopy];

    pub fn label(self) -> &'static str {
        match self {
            Self::ThisPcOnly => t!("place.this_pc"),
            Self::AlsoCopied => t!("place.also_copied"),
            Self::OnlyCopy => t!("place.only_copy"),
        }
    }

    /// In the sentence.
    fn inside(self) -> &'static str {
        match self {
            Self::ThisPcOnly => t!("place.inside.this_pc"),
            Self::AlsoCopied => t!("place.inside.also_copied"),
            Self::OnlyCopy => t!("place.inside.only_copy"),
        }
    }
}

impl Rules {
    /// Takes a value in, or out again when it was in.
    pub fn switch(&mut self, value: Switch) {
        match value {
            Switch::Game(own) => toggle(&mut self.games, own),
            Switch::Moment(kind) => match self.events.iter().position(|own| own.kind == kind) {
                Some(at) => drop(self.events.remove(at)),
                None => self.events.push(MomentRule { kind, at_least: 1 }),
            },
            Switch::Tag(own) => {
                let is_all = self.asks_all_tags();
                let mut tags = self.tags.as_ref().map_or(&[][..], TagRule::tags).to_vec();
                toggle(&mut tags, own);
                self.tags = TagRule::new(tags, is_all);
            }
            Switch::SavedAs(own) => toggle(&mut self.saved_as, own),
            Switch::Starred(own) => {
                self.favourite = Some(own).filter(|own| self.favourite != Some(*own));
            }
            Switch::LastDays(days) => self.created = Some(Created::LastDays(days)),
            Switch::Place(own) => toggle(&mut self.places, own),
        }
    }

    pub fn set_at_least(&mut self, kind: &str, count: u32) {
        if let Some(rule) = self.events.iter_mut().find(|own| own.kind == kind) {
            rule.at_least = count.max(1);
        }
    }

    pub fn asks_all_tags(&self) -> bool {
        self.tags.as_ref().is_some_and(TagRule::asks_all)
    }

    pub fn ask_all_tags(&mut self, is_all: bool) {
        let tags = self.tags.as_ref().map_or(&[][..], TagRule::tags).to_vec();
        self.tags = TagRule::new(tags, is_all);
    }
}

/// A value of a list that the user clicked.
#[data]
pub enum Switch {
    Game(String),
    Moment(String),
    Tag(String),
    SavedAs(SavedAs),
    Starred(bool),
    LastDays(u32),
    Place(Kept),
}

impl Switch {
    /// Its name in a handler, unlike those of the other values of its part.
    pub fn key(&self) -> String {
        match self {
            Self::Game(own) | Self::Moment(own) | Self::Tag(own) => own.clone(),
            Self::SavedAs(own) => format!("{own:?}"),
            Self::Starred(own) => own.to_string(),
            Self::LastDays(days) => days.to_string(),
            Self::Place(own) => format!("{own:?}"),
        }
    }

    pub fn read(part: Part, key: String) -> Option<Self> {
        let is_it = |own: &dyn std::fmt::Debug| format!("{own:?}") == key;
        Some(match part {
            Part::SavedAs => Self::SavedAs(SavedAs::ALL.into_iter().find(|own| is_it(own))?),
            Part::Places => Self::Place(Kept::ALL.into_iter().find(|own| is_it(own))?),
            Part::Favourite => Self::Starred(key == "true"),
            Part::Created => Self::LastDays(key.parse().ok()?),
            Part::Games => Self::Game(key),
            Part::Moments => Self::Moment(key),
            Part::Tags => Self::Tag(key),
            Part::Facets | Part::Duration | Part::Title => return None,
        })
    }
}

fn toggle<T: PartialEq>(held: &mut Vec<T>, value: T) {
    match held.iter().position(|own| *own == value) {
        Some(at) => drop(held.remove(at)),
        None => held.push(value),
    }
}
