//! "Save as collection" in the library's filter: the wall's filter as a collection's rules.
//!
//! Every field of the library's filter has its rule: the game, the tag (any of one), the place,
//! the favourites and the chosen game's facets, moment and way saved. A moment that is a
//! streak's count ("3K") becomes "at least 3" of the kind the streak counts, which is how a rule
//! counts a streak (`bsp_model::clip::tally`); a moment no clip at hand describes keeps its kind.
//! The collection picked and the search are not part of it: a collection inside a collection is
//! a sub-collection, and the search is a moment's typing, not kept (the filter's own module doc).

use bsp_model::clip::kinds::{self, MarkerKind};
use bsp_model::collection::ClipFilter;
use bsp_model::collection::filter::{EventRule, TagRule};

use crate::logic::filter::Filter;
use crate::logic::place::Where;

/// The rules of `filter`, the moments read by `kinds` (module doc).
pub fn rules_of(filter: &Filter, kinds: &[MarkerKind]) -> ClipFilter {
    let sub = &filter.sub;
    let event = sub.moment.as_ref().map(|moment| {
        let streak = kinds::find(kinds, &moment.kind).and_then(|kind| kind.streak_of.clone());
        match (streak, moment.value) {
            (Some(counted), Some(count)) => EventRule { kind: counted, at_least: count },
            _ => EventRule { kind: moment.kind.clone(), at_least: 1 },
        }
    });
    let facets = bsp_model::clip::FacetKind::ALL.into_iter().filter_map(|kind| {
        sub.facet(kind).map(|value| bsp_model::clip::Facet { kind, value: value.to_owned() })
    });
    ClipFilter {
        games: filter.game.clone().into_iter().collect(),
        events: event.into_iter().collect(),
        tags: filter.tag.clone().map(|tag| TagRule::AnyOf(vec![tag])),
        saved_as: sub.saved_as.into_iter().collect(),
        favourite: filter.favourites.then_some(true),
        facets: facets.collect(),
        places: filter.place.map(Where::kind).into_iter().collect(),
        ..ClipFilter::default()
    }
    .cleaned()
}

/// Whether the filter narrows by anything a collection can keep (module doc).
pub fn can_save(filter: &Filter) -> bool {
    filter.narrowings().next().is_some()
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::kinds::MarkerKind;
    use bsp_model::collection::filter::{EventRule, TagRule};
    use bsp_model::game::GameId;

    use super::{can_save, rules_of};
    use crate::logic::filter::Filter;
    use crate::logic::moment::Moment;
    use crate::logic::place::Where;
    use crate::logic::tests::{described, marker, valued};

    #[test]
    fn the_library_filter_becomes_the_same_rules() {
        let mut kinds: Vec<MarkerKind> = described(&[marker("kill"), valued("multi_kill", 3)]);
        if let Some(streak) = kinds.iter_mut().find(|kind| kind.id == "multi_kill") {
            streak.streak_of = Some("kill".to_owned());
        }
        let mut filter = Filter {
            game: Some(GameId::new("cs2")),
            tag: Some("clutch".to_owned()),
            place: Some(Where::OnlyCopy),
            favourites: true,
            ..Filter::default()
        };
        filter.sub.moment = Some(Moment { kind: "multi_kill".to_owned(), value: Some(3) });
        assert!(can_save(&filter));
        let rules = rules_of(&filter, &kinds);
        assert_eq!(rules.games, [GameId::new("cs2")]);
        assert_eq!(rules.events, [EventRule { kind: "kill".to_owned(), at_least: 3 }], "3K");
        assert_eq!(rules.tags, Some(TagRule::AnyOf(vec!["clutch".to_owned()])));
        assert_eq!(rules.favourite, Some(true));
        assert_eq!(rules.places, [bsp_model::clip::PlaceKind::OnlyCopy]);
        assert!(!can_save(&Filter::default()), "nothing to keep");
    }
}
