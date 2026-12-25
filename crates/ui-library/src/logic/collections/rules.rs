//! A collection's rules as its rule line reads and edits them: one sentence over its `ClipFilter`,
//! "Clips from Counter-Strike 2 with an ace in the last 90 days", each part a muted lead and a
//! value the user clicks to change.
//!
//! - **One part per field** the filter sets ([`Rule`]), in the order the sentence reads best:
//!   the game, the moments, the tags, the way it was saved, the star, the time, the place, then
//!   what only a newer or a saved library filter sets (the facets, the length, the title).
//! - **Edits are small and total**: each takes the filter and one value and returns it changed
//!   ([`toggle_game`], [`set_at_least`], ...); a field left with nothing is cleared, so the
//!   filter never holds a rule that narrows nothing (`ClipFilter::cleaned` on the save).
//! - **Words come from the library**: a game by the name its newest clip carries, a moment by the
//!   words the clips' own kinds have, through [`Words`]. A kind no clip at hand describes reads as
//!   its id.
//! - **What the line edits**: the games, the moments with their least count, the tags with "any" or
//!   "all", the way saved, the star, the last N days and the place. A rule of the other fields (a
//!   date range, the length, the title, the facets) shows and can be removed; the line has no
//!   editor for them.

use bsp_i18n::{Value, inside, t};
use bsp_model::clip::kinds::{self, MarkerKind};
use bsp_model::clip::words::facet as said;
use bsp_model::clip::{ClipKind, PlaceKind};
use bsp_model::collection::ClipFilter;
use bsp_model::collection::filter::{DateRule, EventRule, TagRule};
use bsp_model::game::GameId;

use crate::logic::place::Where;

/// The choices "in the last N days" offers.
pub const LAST_DAYS: [u32; 4] = [7, 30, 90, 365];

/// One part of the rule line: one field of the filter (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rule {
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

impl Rule {
    /// Every part, in the sentence's order.
    pub const ALL: [Self; 10] = [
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

    /// The parts "+ Rule" offers: those the line can edit (module doc).
    pub const EDITABLE: [Self; 7] = [
        Self::Games,
        Self::Moments,
        Self::Tags,
        Self::SavedAs,
        Self::Favourite,
        Self::Created,
        Self::Places,
    ];

    /// The name of the part in "+ Rule"'s list and as its value's accessible name.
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

    /// The muted words before the value.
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

    pub const fn is_editable(self) -> bool {
        !matches!(self, Self::Facets | Self::Duration | Self::Title)
    }

    /// Whether `filter` sets this part.
    pub fn is_set(self, filter: &ClipFilter) -> bool {
        match self {
            Self::Games => !filter.games.is_empty(),
            Self::Moments => !filter.events.is_empty(),
            Self::Tags => filter.tags.is_some(),
            Self::SavedAs => !filter.saved_as.is_empty(),
            Self::Favourite => filter.favourite.is_some(),
            Self::Created => filter.created.is_some(),
            Self::Places => !filter.places.is_empty(),
            Self::Facets => !filter.facets.is_empty(),
            Self::Duration => filter.duration.is_some(),
            Self::Title => filter.title.is_some(),
        }
    }
}

/// How the line names games and moments (module doc, Words come from the library).
pub struct Words<'a> {
    pub game_name: &'a dyn Fn(&GameId) -> Option<String>,
    pub kinds: &'a [MarkerKind],
}

impl Words<'_> {
    pub fn game(&self, game: &GameId) -> String {
        (self.game_name)(game).unwrap_or_else(|| game.as_str().to_owned())
    }

    /// "an ace", "3 kills": the words of `rule`.
    pub fn event(&self, rule: &EventRule) -> String {
        let kind = kinds::find(self.kinds, &rule.kind);
        let (one, many) = kind.map_or_else(
            || (rule.kind.clone(), rule.kind.clone()),
            |kind| (inside(kind.one()), inside(kind.many())),
        );
        if rule.at_least > 1 { format!("{} {many}", rule.at_least) } else { with_article(&one) }
    }

    /// The kind's own plural, for a list of kinds to pick.
    pub fn kind_name(&self, kind: &str) -> String {
        kinds::find(self.kinds, kind).map_or_else(|| kind.to_owned(), |kind| kind.many().to_owned())
    }
}

/// "a kill", "an ace": English picks its article by the word's first letter, a language without
/// that choice reads `other`.
fn with_article(kind: &str) -> String {
    let starts_with_vowel = kind.chars().next().is_some_and(|ch| "aeiou".contains(ch));
    t!("rule.one", article = if starts_with_vowel { "an" } else { "a" }, kind)
}

/// The parts `filter` sets, in the sentence's order.
pub fn parts(filter: &ClipFilter) -> Vec<Rule> {
    Rule::ALL.into_iter().filter(|rule| rule.is_set(filter)).collect()
}

/// The value of `rule` in `filter` as the line shows it.
pub fn value(filter: &ClipFilter, rule: Rule, words: &Words<'_>) -> String {
    match rule {
        Rule::Games => or_list(filter.games.iter().map(|game| words.game(game))),
        Rule::Moments => or_list(filter.events.iter().map(|event| words.event(event))),
        Rule::Tags => match &filter.tags {
            Some(TagRule::AnyOf(tags)) => or_list(tags.iter().cloned()),
            Some(TagRule::AllOf(tags)) => {
                let all = tags.iter().cloned().reduce(|left, right| t!("list.and", left, right));
                all.unwrap_or_default()
            }
            None => String::new(),
        },
        Rule::SavedAs => or_list(filter.saved_as.iter().map(|kind| kind_label(*kind).to_owned())),
        Rule::Favourite => match filter.favourite {
            Some(false) => t!("rule.not_starred").to_owned(),
            _ => t!("rule.starred").to_owned(),
        },
        Rule::Created => match filter.created {
            Some(DateRule::LastDays(days)) => t!("rule.last_days", days),
            Some(DateRule::Between { .. }) => t!("rule.set_dates").to_owned(),
            None => String::new(),
        },
        Rule::Places => {
            or_list(filter.places.iter().map(|place| Where::of_kind(*place).inside().to_owned()))
        }
        Rule::Facets => {
            or_list(filter.facets.iter().map(|facet| said(facet.kind, &facet.value).to_owned()))
        }
        Rule::Duration => duration(filter),
        Rule::Title => {
            filter.title.as_ref().map(|title| t!("rule.quoted", title)).unwrap_or_default()
        }
    }
}

/// How a way of saving reads in the line and its list.
pub fn kind_label(kind: ClipKind) -> &'static str {
    match kind {
        ClipKind::Manual => t!("rule.kind.manual"),
        ClipKind::Auto => t!("rule.kind.auto"),
        ClipKind::Recording => t!("rule.kind.recording"),
        ClipKind::Export => t!("rule.kind.edit"),
    }
}

fn or_list(values: impl Iterator<Item = String>) -> String {
    values.reduce(|left, right| t!("list.or", left, right)).unwrap_or_default()
}

fn duration(filter: &ClipFilter) -> String {
    let Some(span) = filter.duration else { return String::new() };
    let secs = |time: bsp_model::time::TimeSpan| {
        t!("rule.seconds", seconds = Value::decimal(time.as_secs_f64(), 0))
    };
    match (span.min, span.max) {
        (Some(min), Some(max)) => t!("rule.between", least = secs(min), most = secs(max)),
        (Some(min), None) => t!("rule.at_least", least = secs(min)),
        (None, Some(max)) => t!("rule.at_most", most = secs(max)),
        (None, None) => String::new(),
    }
}

/// `filter` without `rule`.
#[must_use]
pub fn cleared(mut filter: ClipFilter, rule: Rule) -> ClipFilter {
    match rule {
        Rule::Games => filter.games.clear(),
        Rule::Moments => filter.events.clear(),
        Rule::Tags => filter.tags = None,
        Rule::SavedAs => filter.saved_as.clear(),
        Rule::Favourite => filter.favourite = None,
        Rule::Created => filter.created = None,
        Rule::Places => filter.places.clear(),
        Rule::Facets => filter.facets.clear(),
        Rule::Duration => filter.duration = None,
        Rule::Title => filter.title = None,
    }
    filter
}

fn toggle<T: PartialEq>(list: &mut Vec<T>, value: T) {
    if let Some(at) = list.iter().position(|held| *held == value) {
        list.remove(at);
    } else {
        list.push(value);
    }
}

/// `filter` with `game` in its games, or out of them when it was in.
#[must_use]
pub fn toggle_game(mut filter: ClipFilter, game: GameId) -> ClipFilter {
    toggle(&mut filter.games, game);
    filter
}

/// `filter` with an event rule of `kind` (at least 1), or without it when it had one.
#[must_use]
pub fn toggle_event(mut filter: ClipFilter, kind: &str) -> ClipFilter {
    match filter.events.iter().position(|rule| rule.kind == kind) {
        Some(at) => {
            filter.events.remove(at);
        }
        None => filter.events.push(EventRule { kind: kind.to_owned(), at_least: 1 }),
    }
    filter
}

/// `filter` with the least count of its rule of `kind` set to `at_least` (1 or more).
#[must_use]
pub fn set_at_least(mut filter: ClipFilter, kind: &str, at_least: u32) -> ClipFilter {
    if let Some(rule) = filter.events.iter_mut().find(|rule| rule.kind == kind) {
        rule.at_least = at_least.max(1);
    }
    filter
}

/// `filter` with `tag` in its tags or out of them, keeping "any" or "all".
#[must_use]
pub fn toggle_tag(mut filter: ClipFilter, tag: &str) -> ClipFilter {
    let (mut tags, is_all) = match filter.tags.take() {
        Some(TagRule::AnyOf(tags)) => (tags, false),
        Some(TagRule::AllOf(tags)) => (tags, true),
        None => (Vec::new(), false),
    };
    toggle(&mut tags, tag.to_owned());
    filter.tags = tag_rule(tags, is_all);
    filter
}

/// `filter` whose tags must all be held (`is_all`) or any of them.
#[must_use]
pub fn set_all_tags(mut filter: ClipFilter, is_all: bool) -> ClipFilter {
    let tags = match filter.tags.take() {
        Some(TagRule::AnyOf(tags) | TagRule::AllOf(tags)) => tags,
        None => Vec::new(),
    };
    filter.tags = tag_rule(tags, is_all);
    filter
}

fn tag_rule(tags: Vec<String>, is_all: bool) -> Option<TagRule> {
    if tags.is_empty() {
        return None;
    }
    Some(if is_all { TagRule::AllOf(tags) } else { TagRule::AnyOf(tags) })
}

/// Whether `filter` asks for every tag it names.
pub fn is_all_tags(filter: &ClipFilter) -> bool {
    matches!(filter.tags, Some(TagRule::AllOf(_)))
}

/// Whether `filter` names `tag`.
pub fn has_tag(filter: &ClipFilter, tag: &str) -> bool {
    match &filter.tags {
        Some(TagRule::AnyOf(tags) | TagRule::AllOf(tags)) => tags.iter().any(|held| held == tag),
        None => false,
    }
}

#[must_use]
pub fn toggle_saved_as(mut filter: ClipFilter, kind: ClipKind) -> ClipFilter {
    toggle(&mut filter.saved_as, kind);
    filter
}

#[must_use]
pub fn set_favourite(mut filter: ClipFilter, favourite: Option<bool>) -> ClipFilter {
    filter.favourite = favourite;
    filter
}

#[must_use]
pub fn set_last_days(mut filter: ClipFilter, days: Option<u32>) -> ClipFilter {
    filter.created = days.map(DateRule::LastDays);
    filter
}

#[must_use]
pub fn toggle_place(mut filter: ClipFilter, place: PlaceKind) -> ClipFilter {
    toggle(&mut filter.places, place);
    filter
}

/// The filter a new rule of `rule` starts as on `filter`: the first value the library offers,
/// or none where the field has no first value (`first_game`, `first_kind`, `first_tag` from the
/// library). `None` when the field cannot start with a value.
pub fn started(
    filter: ClipFilter,
    rule: Rule,
    (first_game, first_kind, first_tag): (Option<GameId>, Option<&str>, Option<&str>),
) -> Option<ClipFilter> {
    let started = match rule {
        Rule::Games => toggle_game(filter, first_game?),
        Rule::Moments => toggle_event(filter, first_kind?),
        Rule::Tags => toggle_tag(filter, first_tag?),
        Rule::SavedAs => toggle_saved_as(filter, ClipKind::Manual),
        Rule::Favourite => set_favourite(filter, Some(true)),
        Rule::Created => set_last_days(filter, Some(30)),
        Rule::Places => toggle_place(filter, PlaceKind::ThisPcOnly),
        Rule::Facets | Rule::Duration | Rule::Title => return None,
    };
    Some(started)
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::{ClipKind, PlaceKind};
    use bsp_model::collection::ClipFilter;
    use bsp_model::collection::filter::{DateRule, EventRule};
    use bsp_model::game::GameId;

    use super::{Rule, Words, cleared, parts, set_at_least, toggle_event, toggle_game, value};
    use crate::logic::tests::{described, marker};

    fn cs2() -> GameId {
        GameId::new("cs2")
    }

    #[test]
    fn the_line_reads_the_boards_sentence() {
        let kinds = described(&[marker("kill"), marker("ace")]);
        let name = |game: &GameId| (game.as_str() == "cs2").then(|| "Counter-Strike 2".to_owned());
        let words = Words { game_name: &name, kinds: &kinds };
        let filter = ClipFilter {
            games: vec![cs2()],
            events: vec![EventRule { kind: "ace".to_owned(), at_least: 1 }],
            created: Some(DateRule::LastDays(90)),
            ..ClipFilter::default()
        };
        let parts = parts(&filter);
        assert_eq!(parts, [Rule::Games, Rule::Moments, Rule::Created]);
        let read: Vec<String> = parts.iter().map(|&rule| value(&filter, rule, &words)).collect();
        assert_eq!(read, ["Counter-Strike 2", "an ace", "last 90 days"]);
        let three = set_at_least(toggle_event(filter, "kill"), "kill", 3);
        assert_eq!(value(&three, Rule::Moments, &words), "an ace or 3 kills");
    }

    #[test]
    fn a_toggle_takes_a_value_back_and_a_cleared_rule_is_gone() {
        let filter = toggle_game(ClipFilter::default(), cs2());
        assert_eq!(filter.games, [cs2()]);
        assert!(toggle_game(filter.clone(), cs2()).is_empty(), "the second click takes it back");
        let more = super::toggle_saved_as(filter, ClipKind::Auto);
        let more = super::toggle_place(more, PlaceKind::OnlyCopy);
        assert_eq!(parts(&cleared(more, Rule::Games)), [Rule::SavedAs, Rule::Places]);
    }
}
