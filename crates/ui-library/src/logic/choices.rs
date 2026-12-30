//! The lists the wall's filter offers, each value with its number of clips, the most used first:
//! the library's games, the chosen game's sub-filters and the library's tags. Counted once per
//! library change or change of the game ([`super::derived::Derived`]), never per frame.
//!
//! - **Games, tags and places** count over the whole library; places only once some clip has a
//!   copy elsewhere (two values or more).
//! - **Sub-filters** count over the chosen game's clips, and a sub-filter is offered only when
//!   it can narrow them: its list holds two values or more, or one value that some of the game's
//!   clips lack. The facets are read through `Sidecar::facet`, which also knows what an older
//!   clip states (`bsp_model::clip::facets`).
//! - **Moments** are the ones the game's clips hold by their own kinds ([`super::moment`]), each
//!   under the words of the first clip that describes it. Their words are kept for the chosen
//!   moment's chip whether or not the list is offered ([`Choices::moment_label`]).
//! - A value's count is how many clips hold it, not how many the other filters leave of them: the
//!   lists stay still while the user combines filters, and an empty wall names the filter to drop
//!   ([`super::derived::Derived::ways_back`]).

use std::borrow::Borrow;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use bsp_model::clip::words::facet as said;
use bsp_model::clip::{ClipKind, Facet, FacetKind};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;

use super::filter::{Field, Pick};
use super::moment::Moment;
use super::place::Where;

/// One value of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub pick: Pick,
    pub label: String,
    /// [`Self::label`] in lowercase: what typing in a long list is matched against.
    pub key: String,
    /// The clips that hold the value, and the number as the list shows it.
    pub count: usize,
    pub count_text: String,
}

/// The list of one field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub field: Field,
    /// What the field is called in the popover.
    pub name: String,
    /// The list's first row, which stops narrowing by the field ("All maps").
    pub any: String,
    pub values: Vec<Choice>,
}

/// Every list the filter offers now, in the order the filter shows them: the games, the chosen
/// game's sub-filters, the tags.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choices {
    lists: Vec<Options>,
    /// Every moment the chosen game's clips hold, offered or not (module doc, Moments).
    moments: Vec<Choice>,
}

impl Choices {
    /// The lists of `shown` with `game` chosen; the clips of `remote` have no video here.
    pub fn of<E: Borrow<ClipEntry>>(
        shown: &[E],
        game: Option<&GameId>,
        remote: &HashSet<ClipId>,
    ) -> Self {
        let shown: Vec<&ClipEntry> = shown.iter().map(Borrow::borrow).collect();
        let mut lists = Vec::new();
        let mut held = Vec::new();
        let mut offer = |field: Field, values: Vec<Choice>| {
            if !values.is_empty() {
                let (name, any) = (field.label().to_owned(), field.any_label());
                lists.push(Options { field, name, any, values });
            }
        };
        offer(Field::Game, games(&shown));
        if let Some(game) = game {
            let clips: Vec<&ClipEntry> =
                shown.iter().copied().filter(|entry| entry.sidecar.game == *game).collect();
            let narrowing = |values: Vec<Choice>| {
                let narrows = values.len() >= 2
                    || values.first().is_some_and(|only| only.count < clips.len());
                if narrows { values } else { Vec::new() }
            };
            for kind in FacetKind::ALL {
                offer(Field::Facet(kind), narrowing(facets(&clips, kind)));
            }
            held = moments(&clips);
            offer(Field::Moment, narrowing(held.clone()));
            offer(Field::SavedAs, narrowing(kinds(&clips)));
        }
        offer(Field::Tag, tags(&shown));
        let places = places(&shown, remote);
        offer(Field::Place, if places.len() >= 2 { places } else { Vec::new() });
        Self { lists, moments: held }
    }

    /// Puts the list of an add-on first, since a line of it narrows the wall most, or takes it out.
    pub fn set_own(&mut self, list: Option<Options>) {
        self.lists.retain(|held| held.field != Field::Own);
        if let Some(list) = list {
            self.lists.insert(0, list);
        }
    }

    pub fn lists(&self) -> &[Options] {
        &self.lists
    }

    /// The label of the value `pick` in its field's list, while the list holds it.
    pub fn label_of(&self, pick: &Pick) -> Option<&str> {
        let list = self.list(pick.field())?;
        let found = list.values.iter().find(|choice| choice.pick == *pick);
        found.map(|choice| choice.label.as_str())
    }

    /// The list of `field`, while the filter offers it.
    pub fn list(&self, field: Field) -> Option<&Options> {
        self.lists.iter().find(|list| list.field == field)
    }

    /// The words of `moment` as a clip of the chosen game describes it.
    pub fn moment_label(&self, moment: &Moment) -> Option<&str> {
        let found = self
            .moments
            .iter()
            .find(|choice| matches!(&choice.pick, Pick::Moment(held) if held == moment));
        found.map(|choice| choice.label.as_str())
    }

    /// The name of a game the library holds a clip of.
    pub fn game_name(&self, game: &GameId) -> Option<&str> {
        let games = &self.list(Field::Game)?.values;
        let found =
            games.iter().find(|choice| matches!(&choice.pick, Pick::Game(id) if id == game));
        found.map(|choice| choice.label.as_str())
    }
}

/// `counts` as a list: the most used first, then by name.
fn ranked<K>(
    counts: HashMap<K, usize>,
    mut choice: impl FnMut(K) -> (Pick, String),
) -> Vec<Choice> {
    let mut values: Vec<Choice> = counts
        .into_iter()
        .map(|(value, count)| {
            let (pick, label) = choice(value);
            Choice { pick, key: label.to_lowercase(), label, count, count_text: count.to_string() }
        })
        .collect();
    values.sort_by(|a, b| {
        (Reverse(a.count), &a.key, &a.label).cmp(&(Reverse(b.count), &b.key, &b.label))
    });
    values
}

fn count<K: Eq + Hash>(values: impl IntoIterator<Item = K>) -> HashMap<K, usize> {
    let mut counts = HashMap::new();
    for value in values {
        *counts.entry(value).or_insert(0) += 1;
    }
    counts
}

/// The library's games under the name of each one's newest clip.
fn games(shown: &[&ClipEntry]) -> Vec<Choice> {
    let mut names: HashMap<&GameId, &str> = HashMap::new();
    for entry in shown {
        names.entry(&entry.sidecar.game).or_insert(&entry.sidecar.game_name);
    }
    ranked(count(shown.iter().map(|entry| &entry.sidecar.game)), |game| {
        let name = names.get(game).copied().unwrap_or_else(|| game.as_str());
        (Pick::Game(game.clone()), name.to_owned())
    })
}

fn facets(clips: &[&ClipEntry], kind: FacetKind) -> Vec<Choice> {
    let values = clips.iter().filter_map(|entry| entry.sidecar.facet(kind, &entry.video_path));
    ranked(count(values), |value| {
        (Pick::Facet(Facet { kind, value: value.to_owned() }), said(kind, value).to_owned())
    })
}

/// A clip counts once for each kind of moment it holds, however many of them.
fn moments(clips: &[&ClipEntry]) -> Vec<Choice> {
    let mut held: Vec<Moment> = Vec::new();
    let mut counts: HashMap<Moment, usize> = HashMap::new();
    let mut labels: HashMap<Moment, String> = HashMap::new();
    for entry in clips {
        let sidecar = &entry.sidecar;
        held.clear();
        held.extend(sidecar.markers.iter().flat_map(|marker| Moment::of(marker, &sidecar.kinds)));
        held.sort_unstable();
        held.dedup();
        for moment in &held {
            *counts.entry(moment.clone()).or_insert(0) += 1;
            if !labels.contains_key(moment) {
                let label = moment.label(&sidecar.kinds).unwrap_or_else(|| moment.bare_label());
                labels.insert(moment.clone(), label);
            }
        }
    }
    ranked(counts, |moment| {
        let label = labels.remove(&moment).unwrap_or_else(|| moment.bare_label());
        (Pick::Moment(moment), label)
    })
}

fn kinds(clips: &[&ClipEntry]) -> Vec<Choice> {
    ranked(count(clips.iter().map(|entry| entry.sidecar.kind)), |kind: ClipKind| {
        (Pick::SavedAs(kind), kind.label().to_owned())
    })
}

/// Where the clips are, in the filter's order rather than by use.
fn places(shown: &[&ClipEntry], remote: &HashSet<ClipId>) -> Vec<Choice> {
    let wheres = shown
        .iter()
        .filter_map(|entry| Where::of(!remote.contains(&entry.id), &entry.sidecar.copies));
    let mut values = ranked(count(wheres), |place| (Pick::Place(place), place.label().to_owned()));
    values.sort_by_key(|choice| match choice.pick {
        Pick::Place(place) => Some(place),
        _ => None,
    });
    values
}

fn tags(shown: &[&ClipEntry]) -> Vec<Choice> {
    let all = shown.iter().flat_map(|entry| entry.sidecar.tags.iter().map(String::as_str));
    ranked(count(all), |tag| (Pick::Tag(tag.to_owned()), tag.to_owned()))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use bsp_model::clip::{ClipKind, Facet, FacetKind};
    use bsp_model::game::GameId;
    use bsp_store::library::ClipEntry;

    use super::{Choices, Options};
    use crate::logic::filter::Filter;
    use crate::logic::filter::{Field, Pick};
    use crate::logic::moment::Moment;
    use crate::logic::place::Where;
    use crate::logic::tests::{clip, copied, kill, valued};

    fn on(mut entry: ClipEntry, facets: &[(FacetKind, &str)]) -> ClipEntry {
        entry.sidecar.facets =
            facets.iter().map(|&(kind, value)| Facet { kind, value: value.to_owned() }).collect();
        entry
    }

    fn tagged(mut entry: ClipEntry, tags: &[&str]) -> ClipEntry {
        entry.sidecar.tags = tags.iter().map(|&tag| tag.to_owned()).collect();
        entry
    }

    fn rows(list: Option<&Options>) -> Vec<(&str, usize)> {
        let values = list.map(|list| list.values.as_slice()).unwrap_or_default();
        values.iter().map(|choice| (choice.label.as_str(), choice.count)).collect()
    }

    fn fields(choices: &Choices) -> Vec<Field> {
        choices.lists().iter().map(|list| list.field).collect()
    }

    fn library() -> Vec<ClipEntry> {
        let (mode, map) = (FacetKind::Mode, FacetKind::Map);
        let triple = valued("multi_kill", 3);
        vec![
            on(clip(1, "cs2", ClipKind::Auto, &[kill(true), kill(true)]), &[(map, "de_mirage")]),
            on(clip(2, "cs2", ClipKind::Auto, &[triple]), &[(map, "de_nuke"), (mode, "Premier")]),
            on(clip(3, "cs2", ClipKind::Auto, &[kill(false)]), &[(map, "de_nuke")]),
            tagged(clip(4, "the-finals", ClipKind::Manual, &[]), &["funny", "clutch"]),
            tagged(clip(5, "kovaaks", ClipKind::Auto, &[]), &["funny"]),
        ]
    }

    #[test]
    fn games_and_tags_count_the_library_most_used_first_then_by_name() {
        let choices = Choices::of(&library(), None, &HashSet::new());
        assert_eq!(fields(&choices), [Field::Game, Field::Tag], "no game, no sub-filter");
        let games = [("Counter-Strike 2", 3), ("kovaaks", 1), ("THE FINALS", 1)];
        assert_eq!(rows(choices.list(Field::Game)), games);
        assert_eq!(rows(choices.list(Field::Tag)), [("funny", 2), ("clutch", 1)]);
        assert_eq!(choices.game_name(&GameId::new("the-finals")), Some("THE FINALS"));
        assert_eq!(choices.game_name(&GameId::new("valorant")), None);
        let key = choices.list(Field::Game).map(|list| list.values[2].key.as_str());
        assert_eq!(key, Some("the finals"), "typing is matched without case");
    }

    #[test]
    fn a_sub_filter_is_offered_only_when_it_can_narrow_the_games_clips() {
        let library = library();
        let choices = Choices::of(&library, Some(&GameId::new("cs2")), &HashSet::new());
        let (mode, map) = (Field::Facet(FacetKind::Mode), Field::Facet(FacetKind::Map));
        assert_eq!(
            fields(&choices),
            [Field::Game, mode, map, Field::Moment, Field::Tag],
            "every cs2 clip is an auto clip and none has a scenario"
        );
        assert_eq!(rows(choices.list(map)), [("de_nuke", 2), ("de_mirage", 1)]);
        assert_eq!(rows(choices.list(mode)), [("Premier", 1)], "one value, and clips without it");
        let moments = [("Kills", 3), ("3K", 1), ("Headshots", 1)];
        assert_eq!(rows(choices.list(Field::Moment)), moments, "two headshots, one clip");
        let headshots = choices.list(Field::Moment).map(|list| list.values[2].pick.clone());
        assert_eq!(headshots, Some(Pick::Moment(Moment::any("headshot"))));
        // The words of a moment whose list is not offered stay known for its chip.
        let kills = [clip(1, "cs2", ClipKind::Auto, &[kill(false)])];
        let alike = Choices::of(&kills, Some(&GameId::new("cs2")), &HashSet::new());
        assert!(alike.list(Field::Moment).is_none(), "every clip holds it: nothing to narrow");
        assert_eq!(alike.moment_label(&Moment::any("kill")), Some("Kills"));
        assert_eq!(alike.moment_label(&Moment::any("revive")), None, "no clip holds one");
        // One map on every clip narrows nothing; two ways of saving do.
        let same = [
            on(clip(1, "cs2", ClipKind::Auto, &[]), &[(FacetKind::Map, "de_nuke")]),
            on(clip(2, "cs2", ClipKind::Recording, &[]), &[(FacetKind::Map, "de_nuke")]),
        ];
        let choices = Choices::of(&same, Some(&GameId::new("cs2")), &HashSet::new());
        assert_eq!(fields(&choices), [Field::Game, Field::SavedAs]);
        assert_eq!(rows(choices.list(Field::SavedAs)), [("Auto clip", 1), ("Recording", 1)]);
        let other = Choices::of(&library, Some(&GameId::new("the-finals")), &HashSet::new());
        assert_eq!(fields(&other), [Field::Game, Field::Tag], "one clip differs in nothing");
    }

    #[test]
    fn places_are_offered_once_a_clip_has_a_copy_and_narrow_to_where_a_clip_is() {
        let library = [
            copied(clip(1, "cs2", ClipKind::Auto, &[]), "Backblaze B2"),
            copied(clip(2, "cs2", ClipKind::Auto, &[]), "Backblaze B2"),
            clip(3, "cs2", ClipKind::Auto, &[]),
        ];
        let remote = HashSet::from([library[1].id]);
        let none = Choices::of(&library[2..], None, &HashSet::new());
        assert_eq!(rows(none.list(Field::Place)), [], "no copy, nothing to narrow");
        let choices = Choices::of(&library, None, &remote);
        let places = [("Only on this PC", 1), ("Also in the cloud", 1), ("Only in the cloud", 1)];
        assert_eq!(rows(choices.list(Field::Place)), places);
        let only = Filter { place: Some(Where::OnlyCopy), ..Filter::default() };
        assert!(only.in_scope(&library[1], false) && !only.in_scope(&library[0], true));
        assert!(!only.in_scope(&library[2], true));
        assert_eq!(only.fields().collect::<Vec<_>>(), [Field::Place]);
    }
}
