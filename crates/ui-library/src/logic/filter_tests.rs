use bsp_model::clip::{ClipKind, Facet, FacetKind};
use bsp_model::game::GameId;
use bsp_store::library::ClipEntry;

use super::{Field, Filter, Pick, Search, search_text};
use crate::logic::moment::Moment;
use crate::logic::tests::{clip, kill, valued};

fn map(value: &str) -> Facet {
    Facet { kind: FacetKind::Map, value: value.to_owned() }
}

fn on(mut entry: ClipEntry, facet: Facet) -> ClipEntry {
    entry.sidecar.facets = vec![facet];
    entry
}

/// A multi-kill of three.
fn triple() -> Moment {
    Moment { kind: "multi_kill".to_owned(), value: Some(3) }
}

fn game(id: &str) -> Pick {
    Pick::Game(GameId::new(id))
}

fn picked(picks: impl IntoIterator<Item = Pick>) -> Filter {
    let mut filter = Filter::default();
    picks.into_iter().for_each(|pick| filter.pick(pick));
    filter
}

#[test]
fn the_favourites_scope_keeps_the_starred_clips() {
    let mut starred = clip(1, "cs2", ClipKind::Manual, &[]);
    starred.sidecar.favourite = true;
    let plain = clip(2, "cs2", ClipKind::Auto, &[]);
    let scope = Filter { favourites: true, ..Filter::default() };
    assert!(scope.in_scope(&starred, true) && !scope.in_scope(&plain, true));
    assert!(Filter::default().in_scope(&plain, true), "without the scope every clip");
}

#[test]
fn a_game_and_a_tag_narrow_to_their_clips() {
    let mut tagged = clip(1, "cs2", ClipKind::Manual, &[]);
    tagged.sidecar.tags = vec!["mirage".to_owned()];
    let other = clip(2, "the-finals", ClipKind::Manual, &[]);
    let cs2 = picked([game("cs2")]);
    assert!(cs2.in_scope(&tagged, true) && !cs2.in_scope(&other, true));
    let tag = picked([Pick::Tag("mirage".to_owned())]);
    assert!(tag.in_scope(&tagged, true) && !tag.in_scope(&other, true));
    assert!(tag.is_scoped() && !Filter::default().is_scoped());
}

#[test]
fn the_sub_filters_narrow_together_with_and() {
    let triple_on_nuke =
        on(clip(1, "cs2", ClipKind::Auto, &[valued("multi_kill", 3)]), map("de_nuke"));
    let kill_on_nuke = on(clip(2, "cs2", ClipKind::Manual, &[kill(false)]), map("de_nuke"));
    let triple_on_mirage =
        on(clip(3, "cs2", ClipKind::Auto, &[valued("multi_kill", 3)]), map("de_mirage"));
    let bare = clip(4, "cs2", ClipKind::Auto, &[]);
    let clips = [&triple_on_nuke, &kill_on_nuke, &triple_on_mirage, &bare];
    let passing = |filter: &Filter| -> Vec<u128> {
        clips.iter().filter(|entry| filter.in_scope(entry, true)).map(|e| e.id.as_u128()).collect()
    };
    let nuke = picked([game("cs2"), Pick::Facet(map("de_nuke"))]);
    assert_eq!(passing(&nuke), [1, 2], "a clip without the facet is not on that map");
    let with_a_kill = picked([game("cs2"), Pick::Moment(Moment::any("kill"))]);
    assert_eq!(passing(&with_a_kill), [1, 2, 3], "a multi-kill is a kill too");
    let both = picked([
        game("cs2"),
        Pick::Facet(map("de_nuke")),
        Pick::Moment(triple()),
        Pick::SavedAs(ClipKind::Auto),
    ]);
    assert_eq!(passing(&both), [1]);
    let fields: Vec<Field> = both.fields().collect();
    let in_order = [Field::Game, Field::Facet(FacetKind::Map), Field::Moment, Field::SavedAs];
    assert_eq!(fields, in_order, "the chips' order");
    assert_eq!(passing(&both.without(Field::Moment)), [1], "the manual clip stays out");
    assert_eq!(passing(&both.without(Field::SavedAs).without(Field::Moment)), [1, 2]);
}

#[test]
fn a_field_holds_one_value_and_another_game_drops_the_sub_filters() {
    let mut filter = picked([game("cs2"), Pick::Facet(map("de_nuke")), Pick::Tag("a".to_owned())]);
    filter.favourites = true;
    filter.pick(Pick::Facet(map("de_mirage")));
    assert!(
        filter.holds(&Pick::Facet(map("de_mirage"))) && !filter.holds(&Pick::Facet(map("de_nuke")))
    );
    assert_eq!(filter.sub.facet(FacetKind::Map), Some("de_mirage"), "one map at a time");
    filter.pick(game("cs2"));
    assert!(filter.is_set(Field::Facet(FacetKind::Map)), "the same game keeps them");
    filter.pick(game("kovaaks"));
    let fields: Vec<Field> = filter.fields().collect();
    assert_eq!(fields, [Field::Game, Field::Tag, Field::Favourites], "the tag is no sub-filter");
    filter.pick(Pick::SavedAs(ClipKind::Recording));
    filter.drop_field(Field::Game);
    assert!(!filter.is_set(Field::SavedAs), "no game, no sub-filter");
    filter.search = "ace".to_owned();
    filter.clear();
    assert!(!filter.is_scoped() && filter.is_searching(), "clear all leaves the search");
    assert!(Field::Moment.is_sub() && !Field::Tag.is_sub() && !Field::Game.is_sub());
    assert_eq!(Field::Facet(FacetKind::Map).any_label(), "All maps");
}

#[test]
fn every_search_word_must_match_title_game_kind_or_event() {
    let entry = clip(1, "cs2", ClipKind::Auto, &[kill(true), valued("clutch", 2)]);
    let text = search_text(&entry, "Ancient overtime");
    let found =
        ["", "  ", "counter-STRIKE", "headshot", "HEADSHOTS", "clutch 1v2", "auto ancient", "kill"];
    for query in found {
        assert!(Search::new(query).matches(&text), "{query:?} finds it in {text:?}");
    }
    for query in ["revive", "counter revive", "manual", "1v3"] {
        assert!(!Search::new(query).matches(&text), "{query:?} must not find it");
    }
}

#[test]
fn a_search_word_finds_a_clip_by_its_tags() {
    let mut entry = clip(1, "cs2", ClipKind::Manual, &[]);
    entry.sidecar.tags = vec!["ancient-ace".to_owned(), "scrim".to_owned()];
    let text = search_text(&entry, "Round 4");
    for query in ["scrim", "ancient-ace", "ACE", "scrim ancient"] {
        assert!(Search::new(query).matches(&text), "{query:?} finds it in {text:?}");
    }
    assert!(!Search::new("faceit").matches(&text), "a tag it does not have");
    let untagged = search_text(&clip(2, "cs2", ClipKind::Manual, &[]), "Round 4");
    assert!(!Search::new("scrim").matches(&untagged), "only the tagged clip");
}

#[test]
fn the_whole_filter_persists_but_the_search_does_not_and_any_saved_state_loads() {
    let mut filter = picked([
        game("cs2"),
        Pick::Facet(map("de_nuke")),
        Pick::Moment(triple()),
        Pick::SavedAs(ClipKind::Auto),
        Pick::Tag("mirage".to_owned()),
    ]);
    filter.favourites = true;
    filter.search = "cashout".to_owned();
    let json = serde_json::to_string(&filter).unwrap();
    let back: Filter = serde_json::from_str(&json).unwrap();
    assert!(back.same_kept(&filter) && back.search.is_empty(), "all but the search: {json}");
    assert!(!back.same_kept(&back.without(Field::Moment)), "a sub-filter is kept state too");
    assert!(filter.is_searching() && !Filter::default().is_searching());
    // What the app wrote before the sub-filters.
    let before: Filter =
        serde_json::from_str(r#"{"favourites":true,"game":"cs2","tag":"mirage"}"#).unwrap();
    let fields: Vec<Field> = before.fields().collect();
    assert_eq!(fields, [Field::Game, Field::Tag, Field::Favourites]);
    assert_eq!(before.game, Some(GameId::new("cs2")));
    let old: Filter = serde_json::from_str(r#"{"shelf":{"game":"cs2"},"chip":"auto"}"#).unwrap();
    assert_eq!(old, Filter::default(), "a state of the old rail loads as the whole library");
    let empty: Filter = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, Filter::default(), "a missing state means the whole library");
    // The moment as a build before the clips' own kinds kept it, and one no build reads.
    let kept = |moment: &str| -> Filter {
        let json = format!(r#"{{"game":"cs2","sub":{{"moment":{moment},"saved_as":"auto"}}}}"#);
        serde_json::from_str(&json).unwrap_or_else(|error| panic!("{json}: {error}"))
    };
    let narrowed = picked([game("cs2"), Pick::SavedAs(ClipKind::Auto)]);
    assert!(kept(r#"{"kills":3}"#).same_kept(&picked([
        game("cs2"),
        Pick::Moment(triple()),
        Pick::SavedAs(ClipKind::Auto)
    ])));
    assert!(kept(r#"{"streak":"ace"}"#).same_kept(&narrowed), "no moment, the rest stays");
}
