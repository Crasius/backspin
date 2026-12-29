//! What the page draws from, derived from the [`Model`] once per change, never per frame
//! (RS-PERF-01): the words of every card, the filtered order and the day groups, and what the
//! filter shows of itself: the lists it offers ([`Choices`]), a chip per active field and, over
//! an empty wall, the filters whose removal brings clips back. [`Derived::update`] compares a
//! small stamp each frame and rebuilds only what the change touched: the words when the library
//! or the UTC offset changed, the lists when the library or the chosen game changed, the rest
//! also when the filter or the day changed. A switch of the language builds all of it again from
//! the clips at hand: nothing is read from the disk, and what the wall shows stays where it is.
//!
//! # The picked collection
//!
//! A collection narrows the wall by its members, which the page's collection index counts
//! ([`super::collections::Index`]). The page hands them over with [`Derived::scope`] under a key
//! (the index's version, the collection and its switch); a new key rebuilds the order, the same key
//! costs a comparison. The filter's Collection list comes the same way.
//!
//! # Arrivals (US-04)
//!
//! While the user is scrolled down, a clip that arrives (new to the model: the recorder's save, the
//! editor's trimmed copy, a scan that found one) and would stand before the last card in view waits
//! outside the order. Any count of them would otherwise push the cards in view along their rows and
//! some out of the view. It joins the order when the user is back at the top, or with a new filter,
//! which starts at the top. An arrival after the last card in view joins at once: no card in view
//! moves for it. On a wall with groups any arrival waits, since it can move its whole group; it
//! waits at the top too while the user points at a clip, drags one, holds a menu open or walks the
//! wall by keyboard ([`Hold::All`]).
//!
//! # Groups
//!
//! The add-ons say which clips belong together; the page hands that over with [`Derived::group`]
//! and [`groups::arrange`] puts the filtered clips into the wall's order. What stands together is a
//! [`Section`].

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use bsp_i18n::{Language, language, t};
use bsp_model::clip::ClipKind;
use bsp_model::clip::words::facet as said;
use bsp_model::collection::CollectionId;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;

use super::Model;
use super::choices::{Choices, Options};
use super::filter::{self, Field, Filter, Pick, Search};
use super::groups::{self, Arranged, Group, Groups, Over};
use super::moment::Moment;
use super::place::Where;
use super::words::{self, Day};

/// The words of one card, built once per change of the library or the language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipTexts {
    pub title: String,
    /// "THE FINALS, 0:31, 22:38" ([`words::meta`]).
    pub meta: String,
    /// What the search looks through, lowercase.
    pub haystack: String,
    pub day: Day,
}

/// Clips that stand together on the wall, a day's or a group's: what is over them and their places
/// in [`Derived::order`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// Where it stands: the day's name on the wall, the sticky line and the rail's bubble alike
    /// ("Yesterday", "Thursday, 5 November": [`words::day_label`]); a group's title where the
    /// add-on's order takes the days' place.
    pub label: String,
    /// "23 clips": the day's clips, or what [`Derived::count_days_as`] says; the group's.
    pub count: String,
    pub day: Day,
    /// Whether the day's line stands over it.
    pub opens_day: bool,
    pub over: Over,
    pub range: Range<usize>,
}

/// Which arrivals wait (module doc, Arrivals).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hold {
    #[default]
    None,
    /// Those that would stand before the last card in view.
    Before(ClipId),
    All,
}

/// One active field of the filter as the chip over the wall says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub field: Field,
    /// The field's name before the value ("Map"); empty where the value says it all (a game's
    /// name, "Favourites").
    pub prefix: &'static str,
    pub value: String,
    /// "Remove filter Map `de_nuke`": the name of the chip's remove button.
    pub remove: String,
}

/// One thing that narrows the wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Narrowing {
    Field(Field),
    Search,
}

/// What the members of the picked collection were handed over under (module doc, The picked
/// collection): the index's version, the collection and whether it shows its sub-collections.
pub type ScopeKey = (u64, Option<CollectionId>, bool);

struct Stamp {
    version: u64,
    offset_minutes: i32,
    today: Day,
    filter: Filter,
    language: &'static Language,
}

/// The derived view.
#[derive(Default)]
pub struct Derived {
    texts: Vec<ClipTexts>,
    order: Vec<usize>,
    sections: Vec<Section>,
    stamp: Option<Stamp>,
    /// Every clip of the model at the last update, to tell an arrival.
    known: HashSet<ClipId>,
    /// The arrivals kept out of the order (module doc, Arrivals).
    held: HashSet<ClipId>,
    /// The clips whose video is not on this PC (`Model::remote`), for the place filter.
    remote: HashSet<ClipId>,
    /// The counts the headings say instead of their days' own ([`Self::count_days_as`]).
    counts: HashMap<Day, usize>,
    choices: Choices,
    /// Rises with every new [`Self::choices`].
    choices_version: u64,
    chips: Vec<Chip>,
    ways_back: Vec<Narrowing>,
    /// The picked collection's members, and the key they came under (module doc).
    members: Option<HashSet<ClipId>>,
    scope: Option<ScopeKey>,
    /// A new key handed new members over since the last update: the order and the chips are
    /// built again. Not a new filter: the index's version rises with the library's changes,
    /// whose arrivals still wait (module doc, Arrivals).
    rescoped: bool,
    /// The clips an add-on put on the wall in place of all ([`Self::show_only`]).
    only: Option<HashSet<ClipId>>,
    /// The filter's Collection list, while there is a collection.
    collections: Option<Options>,
    /// What the add-ons group, and what they say on the cards of single clips (module doc,
    /// Groups).
    groups: Groups,
    singles: HashMap<usize, usize>,
    /// Rises whenever the order or the sections are made anew.
    arranged: u64,
}

impl Derived {
    /// Brings the view up to `model` and `filter` on `today` at the UTC offset; true when anything
    /// changed. `hold` says which arrivals wait (module doc, Arrivals).
    pub fn update(
        &mut self,
        model: &Model,
        filter: &Filter,
        (today, offset_minutes): (Day, i32),
        hold: Hold,
    ) -> bool {
        let (version, holding) = (model.version(), hold != Hold::None);
        let old = self.stamp.as_ref();
        let filter_changed = old.is_none_or(|old| old.filter != *filter);
        let version_changed = old.is_none_or(|old| old.version != version);
        let language = language();
        let language_changed = old.is_none_or(|old| old.language != language);
        let words_changed = version_changed
            || language_changed
            || old.is_none_or(|old| old.offset_minutes != offset_minutes);
        let releases = !holding && !self.held.is_empty();
        let is_same = old.is_some_and(|old| old.today == today) && !releases;
        let rescoped = std::mem::take(&mut self.rescoped);
        if is_same && !filter_changed && !words_changed && !rescoped {
            return false;
        }
        let game_changed = old.is_none_or(|old| old.filter.game != filter.game);
        if !holding || filter_changed {
            self.held.clear();
        }
        let shown = model.shown();
        if version_changed || game_changed || language_changed {
            self.remote.clone_from(model.remote());
            self.choices = Choices::of(shown, filter.game.as_ref(), &self.remote);
            self.choices.set_collections(self.collections.clone());
            self.choices_version += 1;
        }
        if version_changed || filter_changed || rescoped || language_changed {
            self.chips =
                filter.narrowings().map(|field| chip(filter, &self.choices, field)).collect();
        }
        if words_changed {
            self.texts = shown.iter().map(|entry| texts(entry, offset_minutes)).collect();
        }
        let mut arrivals = HashSet::new();
        if version_changed {
            let ids: HashSet<ClipId> = shown.iter().map(|entry| entry.id).collect();
            arrivals = ids.difference(&self.known).copied().collect();
            self.held.retain(|id| ids.contains(id));
            self.known = ids;
        }
        self.select(shown, filter, today, (hold, &arrivals));
        self.ways_back = self.ways_back_of(shown, filter);
        let filter = filter.clone();
        self.stamp = Some(Stamp { version, offset_minutes, today, filter, language });
        true
    }

    /// Hands over the picked collection's members and the filter's Collection list under `key`
    /// (module doc, The picked collection); both are asked for only when the key is new.
    pub fn scope(
        &mut self,
        key: ScopeKey,
        members: impl FnOnce() -> Option<HashSet<ClipId>>,
        list: impl FnOnce() -> Option<Options>,
    ) {
        if self.scope == Some(key) {
            return;
        }
        self.scope = Some(key);
        self.members = members();
        self.collections = list();
        self.choices.set_collections(self.collections.clone());
        self.choices_version += 1;
        self.rescoped = true;
    }

    /// Only these clips stand on the wall, further narrowed by the filter; `None` for all.
    pub fn show_only(&mut self, clips: Option<HashSet<ClipId>>) {
        self.only = clips;
        self.held.clear();
        self.rescoped = true;
    }

    /// Takes what the add-ons group (module doc, Groups); the order is built again with it.
    pub fn group(&mut self, groups: Groups) {
        self.groups = groups;
        self.rescoped = true;
    }

    /// The group at `index` of what the add-ons group ([`Over::Group`], [`Self::single`]).
    pub fn group_at(&self, index: usize) -> Option<&Group> {
        self.groups.all.get(index)
    }

    /// The group of the clip at `index` of [`Model::shown`] that stands without a heading: its
    /// words are the card's.
    pub fn single(&self, index: usize) -> Option<&Group> {
        self.singles.get(&index).and_then(|&group| self.group_at(group))
    }

    /// Rises whenever the order or the sections are made anew.
    pub fn arranged(&self) -> u64 {
        self.arranged
    }

    /// The places in `shown` of the clips that pass `filter`.
    fn passing<'a>(
        &'a self,
        shown: &'a [ClipEntry],
        filter: &'a Filter,
    ) -> impl Iterator<Item = usize> + 'a {
        let search = Search::new(&filter.search);
        shown.iter().enumerate().filter_map(move |(index, entry)| {
            let is_found =
                self.texts.get(index).is_some_and(|texts| search.matches(&texts.haystack));
            let here = !self.remote.contains(&entry.id);
            let is_member = filter.collection.is_none()
                || self.members.as_ref().is_some_and(|members| members.contains(&entry.id));
            let is_shown = self.only.as_ref().is_none_or(|only| only.contains(&entry.id));
            (is_found && is_member && is_shown && filter.in_scope(entry, here)).then_some(index)
        })
    }

    /// Over an empty wall of a library with clips: each narrowing whose removal alone shows
    /// clips again, the chosen game's sub-filters first and the game itself last, as dropping it
    /// drops them too.
    fn ways_back_of(&self, shown: &[ClipEntry], filter: &Filter) -> Vec<Narrowing> {
        if !self.order.is_empty() || shown.is_empty() || !self.held.is_empty() {
            return Vec::new();
        }
        let last = [Field::Game, Field::Collection];
        let fields = filter.fields().filter(|field| !last.contains(field)).map(Narrowing::Field);
        let search = filter.is_searching().then_some(Narrowing::Search);
        let game = filter.game.is_some().then_some(Narrowing::Field(Field::Game));
        let collection = filter.collection.is_some().then_some(Narrowing::Field(Field::Collection));
        let helps = |narrowing: &Narrowing| {
            let wider = match *narrowing {
                Narrowing::Field(field) => filter.without(field),
                Narrowing::Search => Filter { search: String::new(), ..filter.clone() },
            };
            self.passing(shown, &wider).next().is_some()
        };
        fields.chain(search).chain(game).chain(collection).filter(helps).collect()
    }

    fn select(
        &mut self,
        shown: &[ClipEntry],
        filter: &Filter,
        today: Day,
        (hold, arrivals): (Hold, &HashSet<ClipId>),
    ) {
        self.order = self.passing(shown, filter).collect();
        self.hold(shown, hold, arrivals);
        let day_of = |index: usize| {
            self.texts.get(index).map_or(Day { year: 0, month: 1, day: 1 }, |texts| texts.day)
        };
        let clips = (shown, self.order.as_slice());
        let made = groups::arrange(clips, &self.groups, filter.game.is_some(), day_of);
        let Arranged { stretches, singles } = made;
        let mut in_day: HashMap<Day, usize> = HashMap::new();
        // What stands in an add-on's own order lies under no day's line.
        for stretch in stretches.iter().skip_while(|stretch| !stretch.opens_day) {
            *in_day.entry(stretch.day).or_default() += stretch.clips.len();
        }
        let mut has_day = false;
        self.order.clear();
        self.sections.clear();
        for stretch in stretches {
            let day = stretch.day;
            let start = self.order.len();
            has_day |= stretch.opens_day;
            let group = match &stretch.over {
                _ if has_day => None,
                Over::Group { group, .. } => Some(*group),
                _ => stretch.clips.first().and_then(|clip| singles.get(clip)).copied(),
            };
            let heading = group.and_then(|group| self.groups.all.get(group));
            let (label, count) = match heading {
                Some(group) => (group.own().heading.title.clone(), stretch.clips.len()),
                None => {
                    let own = in_day.get(&day).copied().unwrap_or_default();
                    let count = self.counts.get(&day).copied().unwrap_or(own);
                    (words::day_label(day, today), count)
                }
            };
            self.order.extend(stretch.clips);
            self.sections.push(Section {
                label,
                count: words::clips(count),
                day,
                opens_day: stretch.opens_day,
                over: stretch.over,
                range: start..self.order.len(),
            });
        }
        self.singles = singles;
        self.arranged += 1;
    }

    /// Keeps the arrivals that wait (`hold`) out of the order, with those held already (module
    /// doc, Arrivals).
    fn hold(&mut self, shown: &[ClipEntry], hold: Hold, arrivals: &HashSet<ClipId>) {
        let id_at = |index: usize| shown.get(index).map(|entry| entry.id);
        let end = match hold {
            Hold::None => 0,
            // The order is still the clips' by time.
            Hold::Before(last) if self.groups.is_empty() => {
                let end = self.order.iter().position(|&index| id_at(index) == Some(last));
                end.unwrap_or(self.order.len())
            }
            Hold::Before(_) | Hold::All => self.order.len(),
        };
        let before = self.order.iter().take(end).filter_map(|&index| id_at(index));
        self.held.extend(before.filter(|id| arrivals.contains(id)));
        if !self.held.is_empty() {
            self.order.retain(|&index| id_at(index).is_none_or(|id| !self.held.contains(&id)));
        }
    }

    /// The shots' seam (`bsp-app` `shots_walkthrough`): the headings say these counts for their
    /// days, as a full library would, while the wall draws the shots' few tiles. The app never
    /// calls it, so its headings count their own clips.
    pub fn count_days_as(&mut self, counts: HashMap<Day, usize>) {
        self.counts = counts;
        self.stamp = None;
    }

    /// The words of the clip at `index` of [`Model::shown`].
    pub fn texts(&self, index: usize) -> Option<&ClipTexts> {
        self.texts.get(index)
    }

    /// Indices into [`Model::shown`] the grid shows, newest first.
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// The lists the filter offers, and a number that rises whenever they are counted anew.
    pub fn choices(&self) -> (&Choices, u64) {
        (&self.choices, self.choices_version)
    }

    /// The filter's active fields, in the order their chips stand.
    pub fn chips(&self) -> &[Chip] {
        &self.chips
    }

    /// What to drop to see clips again, while the filter shows none (the empty wall's ways on).
    pub fn ways_back(&self) -> &[Narrowing] {
        &self.ways_back
    }

    /// The clips before and after `id` in the grid's order, for the editor's previous and next.
    pub fn neighbours(&self, model: &Model, id: ClipId) -> (Option<ClipId>, Option<ClipId>) {
        let shown = model.shown();
        let id_at = |place: usize| self.order.get(place).and_then(|&i| shown.get(i)).map(|e| e.id);
        let Some(place) = (0..self.order.len()).find(|&place| id_at(place) == Some(id)) else {
            return (None, None);
        };
        (place.checked_sub(1).and_then(id_at), id_at(place + 1))
    }
}

fn chip(filter: &Filter, choices: &Choices, field: Field) -> Chip {
    let sub = &filter.sub;
    let name = |text: Option<&str>| text.unwrap_or_default().to_owned();
    // As a clip of the game describes it; with none that holds it, as older files do.
    let moment = |picked: &Moment| {
        choices.moment_label(picked).map_or_else(|| picked.bare_label(), str::to_owned)
    };
    let (prefix, value) = match field {
        Field::Collection => {
            let picked = filter.collection.map(Pick::Collection);
            let label = picked.and_then(|pick| choices.label_of(&pick));
            (field.label(), name(label))
        }
        Field::Game => {
            let game = filter.game.as_ref();
            ("", name(game.map(|game| choices.game_name(game).unwrap_or(game.as_str()))))
        }
        Field::Facet(kind) => (field.label(), name(sub.facet(kind).map(|value| said(kind, value)))),
        Field::Moment => (field.label(), sub.moment.as_ref().map(moment).unwrap_or_default()),
        Field::SavedAs => (field.label(), name(sub.saved_as.map(ClipKind::label))),
        Field::Tag => (field.label(), name(filter.tag.as_deref())),
        Field::Place => {
            (field.label(), filter.place.map(Where::label).unwrap_or_default().to_owned())
        }
        Field::Favourites => ("", field.label().to_owned()),
    };
    let remove = if prefix.is_empty() {
        t!("filter.remove", value = &value)
    } else {
        t!("filter.remove_named", name = prefix, value = &value)
    };
    Chip { field, prefix, value, remove }
}

fn texts(entry: &ClipEntry, offset_minutes: i32) -> ClipTexts {
    let sidecar = &entry.sidecar;
    let title = words::title(sidecar);
    ClipTexts {
        meta: words::meta(&sidecar.game_name, sidecar.duration, sidecar.created, offset_minutes),
        haystack: filter::search_text(entry, &title),
        day: Day::of(sidecar.created, offset_minutes),
        title,
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::ClipKind;
    use bsp_model::ids::ClipId;
    use bsp_store::library::LibraryScan;

    use bsp_model::game::GameId;

    use super::{Derived, Hold, Narrowing};
    use crate::logic::filter::{Field, Filter, Pick};
    use crate::logic::moment::Moment;
    use crate::logic::tests::{clip, kill, marker};
    use crate::logic::words::Day;
    use crate::logic::{Model, Written};

    const TODAY: Day = Day { year: 2026, month: 11, day: 6 };

    /// Clips 1 to 3 on the 6th (21:20 to 21:00 UTC), clip 200 on the 5th (12:10 UTC).
    fn model() -> Model {
        let mut favourite = clip(2, "the-finals", ClipKind::Manual, &[marker("revive")]);
        favourite.sidecar.favourite = true;
        let entries = vec![
            clip(1, "cs2", ClipKind::Auto, &[kill(true)]),
            favourite,
            clip(3, "cs2", ClipKind::Recording, &[]),
            clip(200, "cs2", ClipKind::Auto, &[kill(false)]),
        ];
        let mut model = Model::default();
        let started = model.scan_started();
        model.apply_scan(LibraryScan { entries, ..LibraryScan::default() }, started);
        model
    }

    fn ids(derived: &Derived, model: &Model) -> Vec<u128> {
        derived.order().iter().map(|&i| model.shown()[i].id.as_u128()).collect()
    }

    fn sections(derived: &Derived) -> Vec<(&str, std::ops::Range<usize>)> {
        derived.sections().iter().map(|s| (s.label.as_str(), s.range.clone())).collect()
    }

    #[test]
    fn days_group_the_filtered_order_newest_first() {
        let model = model();
        let mut derived = Derived::default();
        assert!(derived.update(&model, &Filter::default(), (TODAY, 0), Hold::None));
        assert_eq!(ids(&derived, &model), [1, 2, 3, 200]);
        assert_eq!(sections(&derived), [("Today", 0..3), ("Yesterday", 3..4)]);
        assert_eq!(
            derived.texts(0).map(|t| t.meta.as_str()),
            Some("Counter-Strike 2, 0:45, 21:20")
        );
        let favourites = Filter { favourites: true, ..Filter::default() };
        assert!(derived.update(&model, &favourites, (TODAY, 0), Hold::None));
        assert_eq!(ids(&derived, &model), [2]);
        assert_eq!(sections(&derived), [("Today", 0..1)], "a day without a clip has no group");
        assert!(
            !derived.update(&model, &favourites, (TODAY, 0), Hold::None),
            "nothing changed, nothing rebuilt"
        );
        assert!(derived.update(&model, &favourites, (Day { day: 7, ..TODAY }, 0), Hold::None));
        assert_eq!(sections(&derived), [("Yesterday", 0..1)], "a new day renames the groups");
    }

    #[test]
    fn the_local_offset_moves_a_clip_into_another_day() {
        let model = model();
        let mut derived = Derived::default();
        // Clip 3 was saved at 21:00 UTC: 00:00 on the 7th at UTC+3, 23:50 on the 6th at 2:50.
        let seventh = Day { day: 7, ..TODAY };
        derived.update(&model, &Filter::default(), (seventh, 180), Hold::None);
        let thursday = "Thursday, 5 November";
        assert_eq!(sections(&derived), [("Today", 0..3), (thursday, 3..4)]);
        derived.update(&model, &Filter::default(), (seventh, 170), Hold::None);
        assert_eq!(sections(&derived), [("Today", 0..2), ("Yesterday", 2..3), (thursday, 3..4)]);
    }

    #[test]
    fn arrivals_before_the_last_card_in_view_wait_until_the_top() {
        let mut model = model();
        let mut derived = Derived::default();
        let filter = Filter::default();
        derived.update(&model, &filter, (TODAY, 0), Hold::None);
        // Scrolled down with clip 3 the last in view: a newer clip would stand before it, an
        // older one after it.
        let hold = Hold::Before(ClipId::from_u128(3));
        let newer = clip(0, "cs2", ClipKind::Manual, &[]);
        let older = clip(300, "cs2", ClipKind::Manual, &[]);
        for entry in [newer, older] {
            model.landed(entry.id, Written::Entry(Box::new(entry)));
        }
        assert!(derived.update(&model, &filter, (TODAY, 0), hold));
        assert_eq!(ids(&derived, &model), [1, 2, 3, 200, 300], "the newer clip waits");
        let further = Hold::Before(ClipId::from_u128(200));
        assert!(!derived.update(&model, &filter, (TODAY, 0), further), "scrolling changes nothing");
        assert_eq!(ids(&derived, &model), [1, 2, 3, 200, 300], "still, while scrolled down");
        // The collections' index builds again after a library change, often a frame after the
        // arrival: its new key is no new filter (a saved clip joins the wall then).
        derived.scope((1, None, true), || None, || None);
        assert!(derived.update(&model, &filter, (TODAY, 0), further), "the new members are taken");
        assert_eq!(ids(&derived, &model), [1, 2, 3, 200, 300], "still waiting after a new scope");
        assert!(derived.update(&model, &filter, (TODAY, 0), Hold::None));
        assert_eq!(ids(&derived, &model), [0, 1, 2, 3, 200, 300], "back at the top it shows");
    }

    #[test]
    fn the_search_and_neighbours_follow_the_grid() {
        let model = model();
        let mut derived = Derived::default();
        let search = Filter { search: "counter".to_owned(), ..Filter::default() };
        derived.update(&model, &search, (TODAY, 0), Hold::None);
        assert_eq!(ids(&derived, &model), [1, 3, 200]);
        let id = ClipId::from_u128;
        assert_eq!(derived.neighbours(&model, id(3)), (Some(id(1)), Some(id(200))));
        assert_eq!(derived.neighbours(&model, id(1)), (None, Some(id(3))));
        assert_eq!(derived.neighbours(&model, id(2)), (None, None), "not in the grid");
        let both = Filter { favourites: true, search: "counter".to_owned(), ..Filter::default() };
        derived.update(&model, &both, (TODAY, 0), Hold::None);
        assert_eq!(ids(&derived, &model), Vec::<u128>::new(), "scope and search narrow together");
    }

    #[test]
    fn the_filter_shows_its_chips_and_an_empty_wall_names_what_to_drop() {
        let model = model();
        let mut derived = Derived::default();
        let mut filter = Filter::default();
        derived.update(&model, &filter, (TODAY, 0), Hold::None);
        let lists = derived.choices().1;
        filter.search = "headshot".to_owned();
        derived.update(&model, &filter, (TODAY, 0), Hold::None);
        assert_eq!(derived.choices().1, lists, "a search counts no list anew");
        assert_eq!(derived.ways_back(), [], "clips show");
        filter.pick(Pick::Game(GameId::new("cs2")));
        filter.pick(Pick::SavedAs(ClipKind::Recording));
        derived.update(&model, &filter, (TODAY, 0), Hold::None);
        assert!(derived.choices().1 > lists, "the game's sub-filters are counted");
        assert!(derived.choices().0.list(Field::SavedAs).is_some());
        let chips: Vec<_> = derived.chips().iter().map(|c| (c.prefix, c.value.as_str())).collect();
        assert_eq!(chips, [("", "Counter-Strike 2"), ("Saved as", "Recording")]);
        let remove = derived.chips().last().map(|chip| chip.remove.as_str());
        assert_eq!(remove, Some("Remove filter Saved as Recording"));
        assert_eq!(ids(&derived, &model), Vec::<u128>::new());
        let (saved, game) = (Narrowing::Field(Field::SavedAs), Narrowing::Field(Field::Game));
        assert_eq!(derived.ways_back(), [saved, Narrowing::Search, game], "each alone helps");
        let mut starred = Filter { favourites: true, ..Filter::default() };
        starred.pick(Pick::Game(GameId::new("cs2")));
        derived.update(&model, &starred, (TODAY, 0), Hold::None);
        let favourites = Narrowing::Field(Field::Favourites);
        assert_eq!(derived.ways_back(), [favourites, game], "no cs2 clip is starred");
        // A kept moment no clip of the game describes any more (its clips deleted, or the
        // `{"kills":3}` of an older build restored): the chip says its words, never an id.
        let mut kept = Filter::default();
        kept.pick(Pick::Game(GameId::new("cs2")));
        kept.pick(Pick::Moment(Moment { kind: "multi_kill".to_owned(), value: Some(3) }));
        derived.update(&model, &kept, (TODAY, 0), Hold::None);
        let chip = derived.chips().last().map(|chip| (chip.value.as_str(), chip.remove.as_str()));
        assert_eq!(chip, Some(("3K", "Remove filter Moment 3K")));
        starred.search = "nothing has this".to_owned();
        derived.update(&model, &starred, (TODAY, 0), Hold::None);
        assert_eq!(derived.ways_back(), [], "no single filter is the cause");
    }
}
