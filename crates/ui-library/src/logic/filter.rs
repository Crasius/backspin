//! What the user narrows the wall to: a line of an add-on's list beside it ([`Own`]: the rail picks
//! it, the popover's field too), a game and, within it, that game's own sub-filters (the
//! facets of its sessions, the kind of moment, how the clip was saved), a tag, where the clip is
//! (on this PC, also or only in the cloud: [`super::place::Where`]), the favourites, and a search.
//! Pure predicates on one entry, so the derived view ([`super::derived::Derived`]) runs them once
//! per change.
//!
//! - A [`Field`] holds one value at most (a [`Pick`]); the fields combine with "and".
//! - The sub-filters belong to the chosen game: another game, or none, drops them
//!   ([`Filter::pick`], [`Filter::drop_field`]). The lists a field offers and their clip counts
//!   are [`super::choices::Choices`].
//! - The search splits into words; a clip matches when every word is part of its search text: its
//!   title, game, kind, its tags (`ancient-ace`) and the names of its events (`kill`, `kills`,
//!   `headshot`, `3k`, `clutch 1v2`), without case. "cs2 headshot" finds Counter-Strike 2 clips
//!   with a headshot when the game is named so; "finals revive" finds THE FINALS clips with a
//!   revive. The names are those of the clip's own kinds (`bsp_model::clip::kinds`).
//!
//! Everything but the search persists across restarts. Fields a saved state holds that this filter
//! does not know are ignored and missing ones take their default, so a state saved before the
//! sub-filters loads; a kept moment this build cannot read is no moment (`super::moment::read`).

use bsp_i18n::{inside, t};
use bsp_model::clip::kinds::{self, MarkerKind};
use bsp_model::clip::{ClipKind, Facet, FacetKind};
use bsp_model::game::GameId;
use bsp_store::library::ClipEntry;
use serde::{Deserialize, Deserializer, Serialize};

use super::moment::{self, Moment};
use super::place::Where;

/// One thing the wall is narrowed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    /// A line of an add-on's list ([`Own`]); the wall's head names it, so it has no chip. Its words
    /// are the add-on's ([`super::choices::Options`]), none are here.
    Own,
    Game,
    /// A fact of the clip's session (its mode, map, scenario); of the chosen game.
    Facet(FacetKind),
    /// The kind of moment the clip holds; of the chosen game.
    Moment,
    /// How the clip was saved; of the chosen game.
    SavedAs,
    Tag,
    /// Where the clip is.
    Place,
    Favourites,
}

impl Field {
    /// The field's name in the filter and on its chip.
    pub fn label(self) -> &'static str {
        match self {
            Self::Own => "",
            Self::Game => t!("field.game"),
            Self::Facet(kind) => kind.label(),
            Self::Moment => t!("field.moment"),
            Self::SavedAs => t!("field.saved_as"),
            Self::Tag => t!("field.tag"),
            Self::Place => t!("field.place"),
            Self::Favourites => t!("field.favourites"),
        }
    }

    /// The words for "not narrowed by this": the first row of the field's list, and the way on
    /// an empty wall offers.
    pub fn any_label(self) -> String {
        match self {
            Self::Own => String::new(),
            Self::Game => t!("any.game").to_owned(),
            Self::Facet(kind) => t!("any.facet", kinds = inside(kind.plural())),
            Self::Moment => t!("any.moment").to_owned(),
            Self::SavedAs => t!("any.saved_as").to_owned(),
            Self::Tag => t!("any.tag").to_owned(),
            Self::Place => t!("any.place").to_owned(),
            Self::Favourites => t!("any.favourites").to_owned(),
        }
    }
}

/// A line of an add-on's list beside the wall, by the add-on's own key for it
/// (`backspin_contract::view::Shows::key`): the wall shows its clips in place of all.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub struct Own {
    /// Empty for one that was picked before the list was an add-on's: whoever has the key has it.
    pub addon: String,
    pub key: String,
}

impl Own {
    pub fn new(addon: impl Into<String>, key: impl Into<String>) -> Self {
        Self { addon: addon.into(), key: key.into() }
    }
}

impl<'de> Deserialize<'de> for Own {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Kept {
            Key(String),
            Own { addon: String, key: String },
        }
        Ok(match Kept::deserialize(from)? {
            Kept::Key(key) => Self { addon: String::new(), key },
            Kept::Own { addon, key } => Self { addon, key },
        })
    }
}

/// One value of a field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Own(Own),
    Game(GameId),
    Facet(Facet),
    Moment(Moment),
    SavedAs(ClipKind),
    Tag(String),
    Place(Where),
}

impl Pick {
    pub fn field(&self) -> Field {
        match self {
            Self::Own(_) => Field::Own,
            Self::Game(_) => Field::Game,
            Self::Facet(facet) => Field::Facet(facet.kind),
            Self::Moment(_) => Field::Moment,
            Self::SavedAs(_) => Field::SavedAs,
            Self::Tag(_) => Field::Tag,
            Self::Place(_) => Field::Place,
        }
    }
}

/// The chosen game's own narrowing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubFilter {
    /// One value per kind at most, in the kinds' order.
    facets: Vec<Facet>,
    #[serde(deserialize_with = "moment::read")]
    pub moment: Option<Moment>,
    pub saved_as: Option<ClipKind>,
}

impl SubFilter {
    /// The value the wall is narrowed to for `kind`.
    pub fn facet(&self, kind: FacetKind) -> Option<&str> {
        self.facets.iter().find(|facet| facet.kind == kind).map(|facet| facet.value.as_str())
    }

    fn set_facet(&mut self, facet: Facet) {
        self.facets.retain(|held| held.kind != facet.kind);
        self.facets.push(facet);
        self.facets.sort_by_key(|held| held.kind);
    }

    fn holds(&self, entry: &ClipEntry) -> bool {
        let sidecar = &entry.sidecar;
        let has = |facet: &Facet| {
            sidecar.facet(facet.kind, &entry.video_path) == Some(facet.value.as_str())
        };
        self.saved_as.is_none_or(|kind| kind == sidecar.kind)
            && self
                .moment
                .as_ref()
                .is_none_or(|moment| moment.is_in(&sidecar.markers, &sidecar.kinds))
            && self.facets.iter().all(has)
    }
}

/// The user's narrowing of the wall.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    /// Only the clips a line of an add-on's list shows; `None` is all clips.
    #[serde(alias = "collection")]
    pub own: Option<Own>,
    /// Only the starred clips.
    pub favourites: bool,
    /// Only the clips of this game; `None` is "All games".
    pub game: Option<GameId>,
    /// Only the clips with this tag; `None` is "All tags".
    pub tag: Option<String>,
    /// Only the clips in this place; `None` is "Anywhere".
    pub place: Option<Where>,
    /// The sub-filters of [`Self::game`].
    pub sub: SubFilter,
    #[serde(skip)]
    pub search: String,
}

impl Filter {
    /// Whether the search narrows the wall.
    pub fn is_searching(&self) -> bool {
        !self.search.trim().is_empty()
    }

    /// Whether any field narrows the wall.
    pub fn is_scoped(&self) -> bool {
        self.fields().next().is_some()
    }

    /// The fields that narrow the wall, in the order their chips stand: the add-on's line, the
    /// game, its sub-filters, the tag, the place, the favourites.
    pub fn fields(&self) -> impl Iterator<Item = Field> + '_ {
        let facets = FacetKind::ALL.into_iter().map(Field::Facet);
        let rest = [Field::Moment, Field::SavedAs, Field::Tag, Field::Place, Field::Favourites];
        let order = [Field::Own, Field::Game].into_iter().chain(facets).chain(rest);
        order.filter(|&field| self.is_set(field))
    }

    /// The fields the popover sets on top of the line the rail picks: they stand as chips and count
    /// on the filter button; the line says itself in the wall's head.
    pub fn narrowings(&self) -> impl Iterator<Item = Field> + '_ {
        self.fields().filter(|&field| field != Field::Own)
    }

    /// Whether `field` narrows the wall.
    pub fn is_set(&self, field: Field) -> bool {
        match field {
            Field::Own => self.own.is_some(),
            Field::Game => self.game.is_some(),
            Field::Facet(kind) => self.sub.facet(kind).is_some(),
            Field::Moment => self.sub.moment.is_some(),
            Field::SavedAs => self.sub.saved_as.is_some(),
            Field::Tag => self.tag.is_some(),
            Field::Place => self.place.is_some(),
            Field::Favourites => self.favourites,
        }
    }

    /// Whether the wall is narrowed to `pick`.
    pub fn holds(&self, pick: &Pick) -> bool {
        match pick {
            Pick::Own(own) => self.own.as_ref() == Some(own),
            Pick::Game(game) => self.game.as_ref() == Some(game),
            Pick::Facet(facet) => self.sub.facet(facet.kind) == Some(facet.value.as_str()),
            Pick::Moment(moment) => self.sub.moment.as_ref() == Some(moment),
            Pick::SavedAs(kind) => self.sub.saved_as == Some(*kind),
            Pick::Tag(tag) => self.tag.as_ref() == Some(tag),
            Pick::Place(place) => self.place == Some(*place),
        }
    }

    /// Narrows the wall to `pick`; another game drops the sub-filters of the one before.
    pub fn pick(&mut self, pick: Pick) {
        match pick {
            Pick::Own(own) => self.own = Some(own),
            Pick::Game(game) => {
                if self.game.as_ref() != Some(&game) {
                    self.sub = SubFilter::default();
                }
                self.game = Some(game);
            }
            Pick::Facet(facet) => self.sub.set_facet(facet),
            Pick::Moment(moment) => self.sub.moment = Some(moment),
            Pick::SavedAs(kind) => self.sub.saved_as = Some(kind),
            Pick::Tag(tag) => self.tag = Some(tag),
            Pick::Place(place) => self.place = Some(place),
        }
    }

    /// Stops narrowing by `field`; without the game its sub-filters go too.
    pub fn drop_field(&mut self, field: Field) {
        match field {
            Field::Own => self.own = None,
            Field::Game => {
                self.game = None;
                self.sub = SubFilter::default();
            }
            Field::Facet(kind) => self.sub.facets.retain(|facet| facet.kind != kind),
            Field::Moment => self.sub.moment = None,
            Field::SavedAs => self.sub.saved_as = None,
            Field::Tag => self.tag = None,
            Field::Place => self.place = None,
            Field::Favourites => self.favourites = false,
        }
    }

    /// Stops narrowing by every field; the search stays.
    pub fn clear(&mut self) {
        let search = std::mem::take(&mut self.search);
        *self = Self { search, ..Self::default() };
    }

    /// This filter without `field`: what an empty wall would show with one filter less.
    #[must_use]
    pub fn without(&self, field: Field) -> Self {
        let mut wider = self.clone();
        wider.drop_field(field);
        wider
    }

    /// Whether `other` keeps across restarts what this filter keeps: all but the search.
    pub fn same_kept(&self, other: &Self) -> bool {
        self.own == other.own
            && self.favourites == other.favourites
            && self.game == other.game
            && self.tag == other.tag
            && self.place == other.place
            && self.sub == other.sub
    }

    /// Whether `entry`, whose video is on this PC when `here`, passes every field but the add-on's
    /// line, which the derived view checks against the clips it shows.
    pub fn in_scope(&self, entry: &ClipEntry, here: bool) -> bool {
        let sidecar = &entry.sidecar;
        let place = || Where::of(here, &sidecar.copies);
        (!self.favourites || sidecar.favourite)
            && self.place.is_none_or(|wanted| place() == Some(wanted))
            && self.game.as_ref().is_none_or(|game| *game == sidecar.game)
            && self.tag.as_ref().is_none_or(|tag| sidecar.tags.contains(tag))
            && self.sub.holds(entry)
    }
}

/// The search split into lowercase words; empty matches everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Search {
    words: Vec<String>,
}

impl Search {
    pub fn new(text: &str) -> Self {
        Self { words: text.split_whitespace().map(str::to_lowercase).collect() }
    }

    /// Every word is part of `haystack` (a clip's [`search_text`]).
    pub fn matches(&self, haystack: &str) -> bool {
        self.words.iter().all(|word| haystack.contains(word.as_str()))
    }
}

/// What the search looks through for `entry`, lowercase: `title`, the game, the kind, the tags
/// and every event's names by the clip's own kinds: the names of its kind and of every kind
/// that one counts as (a headshot is a kill too, a streak's count the kind it counts), and a
/// value's own words ("3K", "Clutch 1v2"). Built once per change of the library or the
/// language: a search finds the words the wall shows.
pub fn search_text(entry: &ClipEntry, title: &str) -> String {
    let sidecar = &entry.sidecar;
    let mut text = format!("{title} {} {}", sidecar.game_name, sidecar.kind.label());
    for tag in &sidecar.tags {
        push_word(&mut text, tag);
    }
    let held = sidecar.kinds.as_slice();
    for marker in &sidecar.markers {
        let Some(kind) = kinds::find(held, &marker.kind) else {
            push_word(&mut text, &marker.kind);
            continue;
        };
        // A streak's count goes by its own names too; a moment's kind is the first it counts for.
        if kind.is_streak() {
            push_names(&mut text, kind);
        }
        for counted in kinds::counted_for(held, kind) {
            push_names(&mut text, counted);
        }
        if kind.value.is_some() {
            push_word(&mut text, &kind.label(marker.value));
        }
    }
    text.to_lowercase()
}

fn push_names(text: &mut String, kind: &MarkerKind) {
    push_word(text, kind.one());
    push_word(text, kind.many());
}

fn push_word(text: &mut String, word: &str) {
    text.push(' ');
    text.push_str(word);
}

#[cfg(test)]
#[path = "filter_tests.rs"]
mod tests;
