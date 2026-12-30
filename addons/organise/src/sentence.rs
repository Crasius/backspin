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
use crate::rules::{Created, Facet, Kept, Length, MomentRule, Rules, SavedAs, TagRule};

/// The choices "in the last N days" offers.
pub const LAST_DAYS: [u32; 4] = [7, 30, 90, 365];
/// The one a new rule starts with.
const FIRST_LAST_DAYS: u32 = 30;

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

    pub fn from_key(key: &str) -> Option<Self> {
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
    pub fn set_in(rules: &Rules) -> impl Iterator<Item = Self> {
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
                let first_kind = index.kinds_for_rules().next();
                let first_rule =
                    first_kind.map(|kind| MomentRule { kind: kind.id.clone(), at_least: 1 });
                rules.events.extend(first_rule);
            }
            Self::Tags => {
                rules.tags = index.tags.first().map(|tag| TagRule::AnyOf(vec![tag.clone()]));
            }
            Self::SavedAs => rules.saved_as.push(SavedAs::Manual),
            Self::Favourite => rules.favourite = Some(true),
            Self::Created => rules.created = Some(Created::LastDays(FIRST_LAST_DAYS)),
            Self::Places => rules.places.push(Kept::ThisPcOnly),
            Self::Facets | Self::Duration | Self::Title => {}
        }
    }

    /// Its value in the sentence.
    pub fn value(self, rules: &Rules, index: &Index) -> String {
        match self {
            Self::Games => any_of(rules.games.iter().map(|id| game_name(index, id))),
            Self::Moments => any_of(rules.events.iter().map(|rule| moment_words(index, rule))),
            Self::Tags => match &rules.tags {
                Some(TagRule::AnyOf(tags)) => any_of(tags.iter().cloned()),
                Some(TagRule::AllOf(tags)) => {
                    let tags = tags.iter().cloned();
                    tags.reduce(|left, right| t!("list.and", left, right)).unwrap_or_default()
                }
                None => String::new(),
            },
            Self::SavedAs => {
                any_of(rules.saved_as.iter().map(|saved_as| saved_as.in_sentence().to_owned()))
            }
            Self::Favourite if rules.favourite == Some(false) => t!("rule.not_starred").to_owned(),
            Self::Favourite => t!("rule.starred").to_owned(),
            Self::Created => match rules.created {
                Some(Created::LastDays(days)) => t!("rule.last_days", days),
                Some(Created::Between { .. }) => t!("rule.set_dates").to_owned(),
                None => String::new(),
            },
            Self::Places => any_of(rules.places.iter().map(|place| place.in_sentence().to_owned())),
            Self::Facets => {
                let words =
                    |facet: &Facet| index.session_words(&facet.kind, &facet.value).to_owned();
                any_of(rules.facets.iter().map(words))
            }
            Self::Duration => rules.duration.map(length_words).unwrap_or_default(),
            Self::Title => {
                rules.title.as_ref().map(|title| t!("rule.quoted", title)).unwrap_or_default()
            }
        }
    }
}

fn game_name(index: &Index, game_id: &str) -> String {
    let game = index.games.iter().find(|(id, _)| id == game_id);
    game.map_or(game_id, |(_, name)| name).to_owned()
}

/// `an ace`, `3 kills`
fn moment_words(index: &Index, rule: &MomentRule) -> String {
    let kind = index.moment_kind(&rule.kind);
    if rule.at_least > 1 {
        let plural = kind.map_or(rule.kind.clone(), |kind| inside(&kind.many));
        return format!("{} {plural}", rule.at_least);
    }
    let singular = kind.map_or(rule.kind.clone(), |kind| inside(&kind.one));
    let starts_with_vowel = singular.starts_with(['a', 'e', 'i', 'o', 'u']);
    t!("rule.one", article = if starts_with_vowel { "an" } else { "a" }, kind = singular)
}

/// `a, b or c` as every language joins two at a time.
fn any_of(values: impl Iterator<Item = String>) -> String {
    values.reduce(|left, right| t!("list.or", left, right)).unwrap_or_default()
}

/// `10 s to 60 s`, `at least 10 s`
fn length_words(length: Length) -> String {
    let in_words = |secs: f64| t!("rule.seconds", seconds = Value::decimal(secs, 0));
    match length.secs().map(|end| end.map(in_words)) {
        [Some(least), Some(most)] => t!("rule.between", least, most),
        [Some(least), None] => t!("rule.at_least", least),
        [None, Some(most)] => t!("rule.at_most", most),
        [None, None] => String::new(),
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

    fn in_sentence(self) -> &'static str {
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

    fn in_sentence(self) -> &'static str {
        match self {
            Self::ThisPcOnly => t!("place.inside.this_pc"),
            Self::AlsoCopied => t!("place.inside.also_copied"),
            Self::OnlyCopy => t!("place.inside.only_copy"),
        }
    }
}

impl Rules {
    /// Takes a value in, or out again when it was in.
    pub fn toggle(&mut self, value: RuleValue) {
        match value {
            RuleValue::Game(id) => toggle_in(&mut self.games, id),
            RuleValue::Moment(kind) => {
                match self.events.iter().position(|rule| rule.kind == kind) {
                    Some(position) => drop(self.events.remove(position)),
                    None => self.events.push(MomentRule { kind, at_least: 1 }),
                }
            }
            RuleValue::Tag(tag) => {
                let mut tags = self.asked_tags().to_vec();
                toggle_in(&mut tags, tag);
                self.tags = TagRule::new(tags, self.asks_all_tags());
            }
            RuleValue::SavedAs(saved_as) => toggle_in(&mut self.saved_as, saved_as),
            RuleValue::Starred(is_starred) => {
                let was_asked = self.favourite == Some(is_starred);
                self.favourite = (!was_asked).then_some(is_starred);
            }
            RuleValue::LastDays(days) => self.created = Some(Created::LastDays(days)),
            RuleValue::Place(place) => toggle_in(&mut self.places, place),
        }
    }

    pub fn set_at_least(&mut self, kind: &str, count: u32) {
        if let Some(rule) = self.events.iter_mut().find(|rule| rule.kind == kind) {
            rule.at_least = count.max(1);
        }
    }

    pub fn asked_tags(&self) -> &[String] {
        self.tags.as_ref().map_or(&[], TagRule::tags)
    }

    pub fn asks_all_tags(&self) -> bool {
        self.tags.as_ref().is_some_and(TagRule::asks_all)
    }

    pub fn ask_all_tags(&mut self, is_all: bool) {
        self.tags = TagRule::new(self.asked_tags().to_vec(), is_all);
    }
}

/// A value of a list that the user clicked.
#[data]
pub enum RuleValue {
    Game(String),
    Moment(String),
    Tag(String),
    SavedAs(SavedAs),
    Starred(bool),
    LastDays(u32),
    Place(Kept),
}

impl RuleValue {
    /// Its name in a handler, unlike those of the other values of its part.
    pub fn key(&self) -> String {
        match self {
            Self::Game(id) => id.clone(),
            Self::Moment(kind) => kind.clone(),
            Self::Tag(tag) => tag.clone(),
            Self::SavedAs(saved_as) => format!("{saved_as:?}"),
            Self::Starred(is_starred) => is_starred.to_string(),
            Self::LastDays(days) => days.to_string(),
            Self::Place(place) => format!("{place:?}"),
        }
    }

    pub fn from_key(part: Part, key: String) -> Option<Self> {
        let find = |values: &[Self]| values.iter().find(|value| value.key() == key).cloned();
        match part {
            Part::Games => Some(Self::Game(key)),
            Part::Moments => Some(Self::Moment(key)),
            Part::Tags => Some(Self::Tag(key)),
            Part::SavedAs => find(&SavedAs::ALL.map(Self::SavedAs)),
            Part::Places => find(&Kept::ALL.map(Self::Place)),
            Part::Favourite => Some(Self::Starred(key == "true")),
            Part::Created => Some(Self::LastDays(key.parse().ok()?)),
            Part::Facets | Part::Duration | Part::Title => None,
        }
    }
}

fn toggle_in<T: PartialEq>(list: &mut Vec<T>, value: T) {
    match list.iter().position(|held| *held == value) {
        Some(position) => drop(list.remove(position)),
        None => list.push(value),
    }
}
