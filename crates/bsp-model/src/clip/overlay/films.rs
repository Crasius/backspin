//! The pictures and videos the user laid over a clip, or over all clips of a game or of all games ([`Films`]):
//! what each one is, where it stands, when it shows and who lies over whom.
//!
//! - **Its file** lies beside the clip's video as `<stem>.film-<id>` ([`FilmId::extension`]), in the
//!   clip's own right: what the user chose may move or go. The library carries it with the clip
//!   (`bsp_store::library::films`). One of a look many clips follow has one file for all of them
//!   (`bsp_store::library::films::shelf`). An entry whose file is missing is a state and no error: a clip
//!   on another PC has its entries and none of its films' files.
//! - **Times** are the clip's, from its first picture. A film may begin before the clip and end after it.
//!   Whoever cuts from the clip moves them along ([`crate::clip::Sidecar::cut_to`]).
//! - **A place** is a layer's ([`Place`]); the width follows from the film's own size.
//! - **One stack** ([`Films::order`]) of films, by their ids, and drawn layers, by their
//!   `<add-on>/<contribution>`, the lowest first. What it does not name: drawn layers below, films above
//!   them in the order of [`Films::all`].
//! - **An add-on that is switched off** hides its films ([`Films::shown`]); they stay with the clip. One that
//!   is not there hides none: a film is the user's own, and the app shows it by itself.
//! - **An entry this build does not know every word of** is a newer Backspin's ([`Entry::Unknown`]). It is
//!   kept as it stands, also through a cut, whose times it then has from before.
//! - **No word about its sound:** a film is silent. One a later version gives a sound says so.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::Place;
use crate::ids::ClipId;
use crate::time::{Clock, TimeSpan};

/// The films over a clip (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Films {
    pub all: Vec<Entry>,
    /// The stack (module doc).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Entry {
    Film(Box<Film>),
    /// A newer Backspin's (module doc).
    Unknown(Value),
}

/// A picture or a video over a clip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Film {
    pub id: FilmId,
    /// The add-on's contribution it was laid with, `<add-on>/<contribution>`.
    pub of: String,
    /// What the user calls it.
    pub title: String,
    /// It shows.
    pub on: bool,
    /// How round its corners are, in percent: at 100 the shorter side is a half circle.
    #[serde(default, skip_serializing_if = "is_square")]
    pub round: u8,
    pub place: Place,
    /// The size of its own picture in pixels, for its proportions.
    pub size: [u32; 2],
    /// From when on and until when it shows; none while the clip and its own video last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<[TimeSpan; 2]>,
    pub source: Source,
}

/// What a film's file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
    /// A PNG.
    Picture {},
    /// An MP4 of this length that begins at this time of the clip.
    Video { start: TimeSpan, length: TimeSpan },
}

/// A film's name among those of its clip, eight hex digits. A clip made of another one has its films under
/// the same ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FilmId(u32);

/// One of all that lies over a clip ([`Films::stack`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over<'a> {
    /// The drawn layer of this number among those that were asked for.
    Drawn(usize),
    Film(&'a Film),
}

/// What the extension of a film's file begins with.
const EXTENSION: &str = "film-";

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde gives a reference")]
const fn is_square(round: &u8) -> bool {
    *round == 0
}

/// Reads a sidecar's films: a shape this build does not know loads as none, and the clip opens.
pub(in crate::clip) fn read<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Films, D::Error> {
    let own = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(own).unwrap_or_default())
}

impl Films {
    pub fn is_empty(&self) -> bool {
        self.all.is_empty() && self.order.is_empty()
    }

    /// Those this build can show.
    pub fn iter(&self) -> impl Iterator<Item = &Film> {
        self.all.iter().filter_map(|entry| match entry {
            Entry::Film(film) => Some(&**film),
            Entry::Unknown(_) => None,
        })
    }

    pub fn get(&self, id: FilmId) -> Option<&Film> {
        self.iter().find(|film| film.id == id)
    }

    pub fn get_mut(&mut self, id: FilmId) -> Option<&mut Film> {
        self.all.iter_mut().find_map(|entry| match entry {
            Entry::Film(film) if film.id == id => Some(&mut **film),
            Entry::Film(_) | Entry::Unknown(_) => None,
        })
    }

    /// What the user calls the film `id`; empty when it is none of these.
    pub fn title(&self, id: FilmId) -> &str {
        self.get(id).map_or("", |film| &film.title)
    }

    /// Lays `film` over all that is there.
    pub fn add(&mut self, film: Film) {
        self.order.retain(|own| *own != film.id.to_string());
        self.all.push(Entry::Film(Box::new(film)));
    }

    /// Puts `film` where the film `id` is, in the stack too; whether that one was there.
    pub fn replace(&mut self, id: FilmId, film: Film) -> bool {
        let new = film.id.to_string();
        let Some(own) = self.get_mut(id) else { return false };
        *own = film;
        for name in self.order.iter_mut().filter(|own| **own == id.to_string()) {
            name.clone_from(&new);
        }
        true
    }

    /// Takes the film `id` away; its file is the caller's.
    pub fn remove(&mut self, id: FilmId) {
        self.all.retain(|entry| !matches!(entry, Entry::Film(film) if film.id == id));
        self.order.retain(|own| *own != id.to_string());
    }

    /// Those that show somewhere in `part` of the clip, whose add-on none `is_off` (module doc).
    pub fn shown(
        &self,
        part: [TimeSpan; 2],
        is_off: impl Fn(&str) -> bool,
    ) -> impl Iterator<Item = &Film> {
        self.iter().filter(move |film| {
            let shows = || film.shows_in(part[1]).is_some_and(|[_, to]| to > part[0]);
            film.on && shows() && !is_off(film.addon())
        })
    }

    /// The whole stack, the lowest first (module doc): these films and the drawn layers with the names
    /// `drawn`, in the add-ons' order.
    pub fn stack<'a>(&'a self, drawn: &[&str]) -> Vec<Over<'a>> {
        let place = |name: &str| self.order.iter().position(|own| own == name);
        let ranked = |name: &str, unnamed: (u8, usize)| place(name).map_or(unnamed, |at| (1, at));
        let drawn = drawn.iter().enumerate();
        let mut all: Vec<_> =
            drawn.map(|(at, name)| (ranked(name, (0, at)), Over::Drawn(at))).collect();
        let films = self.iter().enumerate();
        all.extend(films.map(|(at, own)| (ranked(&own.id.to_string(), (2, at)), Over::Film(own))));
        all.sort_by_key(|(rank, _)| *rank);
        all.into_iter().map(|(_, over)| over).collect()
    }

    /// Puts the film `id` over the next one of the stack, or under it: of these films and the drawn layers
    /// `drawn` ([`Films::stack`]). What the order names beyond them keeps its place.
    pub fn step(&mut self, id: FilmId, drawn: &[&str], is_up: bool) {
        let own = id.to_string();
        let films: Vec<String> = self.iter().map(|film| film.id.to_string()).collect();
        let is_unnamed = |name: &str| !self.order.iter().any(|own| own == name);
        let below = drawn.iter().filter(|name| is_unnamed(name)).map(|name| (*name).to_owned());
        let above = films.iter().filter(|name| is_unnamed(name)).cloned();
        let mut all: Vec<String> = below.chain(self.order.iter().cloned()).chain(above).collect();
        let is_there =
            |name: &String| drawn.contains(&name.as_str()) || films.iter().any(|film| film == name);
        let Some(from) = all.iter().position(|name| *name == own) else { return };
        let to = if is_up {
            (from + 1..all.len()).find(|at| is_there(&all[*at]))
        } else {
            (0..from).rev().find(|at| is_there(&all[*at]))
        };
        let Some(to) = to else { return };
        let name = all.remove(from);
        all.insert(to, name);
        self.order = all;
    }

    /// A name for what `shown` of these films look like over the clip: another film, place, time or order gives
    /// another one. It says nothing of what they are.
    pub fn mark<'a>(&'a self, shown: impl Iterator<Item = &'a Film>) -> String {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for film in shown {
            let at = self.order.iter().position(|own| *own == film.id.to_string());
            let own = (film.id, film.round, film.place, film.shown, film.source, at);
            // FNV-1a, which is the same in every version.
            for byte in serde_json::to_vec(&own).unwrap_or_default() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        format!("{hash:016x}")
    }

    /// Of every entry, also of those it cannot show: whose files belong to the clip.
    pub fn ids(&self) -> impl Iterator<Item = FilmId> + '_ {
        self.all.iter().filter_map(|entry| match entry {
            Entry::Film(film) => Some(film.id),
            Entry::Unknown(own) => own.get("id")?.as_str()?.parse().ok(),
        })
    }

    /// Moves them along with a clip that lost `from` at its start and is `length` long now. A film of which
    /// nothing shows any more goes.
    pub(in crate::clip) fn cut_to(&mut self, from: TimeSpan, length: TimeSpan) {
        let mut gone = Vec::new();
        self.all.retain_mut(|entry| {
            let Entry::Film(film) = entry else { return true };
            film.cut_to(from, length);
            let stays = film.shows_in(length).is_some();
            if !stays {
                gone.push(film.id.to_string());
            }
            stays
        });
        self.order.retain(|own| !gone.contains(own));
    }
}

impl Film {
    /// The add-on it was laid with.
    pub fn addon(&self) -> &str {
        self.of.split_once('/').map_or(&*self.of, |(addon, _)| addon)
    }

    /// From when on and until when it shows on a clip of this `length`, switched on or not; `None` when it
    /// never does.
    pub fn shows_in(&self, length: TimeSpan) -> Option<[TimeSpan; 2]> {
        let within =
            |[from, to]: [TimeSpan; 2], own: [TimeSpan; 2]| [from.max(own[0]), to.min(own[1])];
        let mut span = [TimeSpan::ZERO, length];
        if let Source::Video { start, length } = self.source {
            span = within(span, [start, start + length]);
        }
        let [from, to] = self.shown.map_or(span, |shown| within(span, shown));
        (from < to).then_some([from, to])
    }

    fn cut_to(&mut self, from: TimeSpan, length: TimeSpan) {
        if let Source::Video { start, .. } = &mut self.source {
            *start = *start - from;
        }
        let moved = |at: TimeSpan| (at - from).clamp(TimeSpan::ZERO, length);
        self.shown = self.shown.map(|shown| shown.map(moved));
    }
}

impl FilmId {
    /// A new one.
    pub fn new(clock: &dyn Clock) -> Self {
        // The low half of a clip's id is as good as random.
        let [first, second, third, fourth, ..] = ClipId::new(clock).as_u128().to_le_bytes();
        Self(u32::from_le_bytes([first, second, third, fourth]))
    }

    pub const fn from_u32(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn as_u32(self) -> u32 {
        self.0
    }

    /// The extension of its file, without the dot (module doc).
    pub fn extension(self) -> String {
        format!("{EXTENSION}{self}")
    }

    /// The film whose file has this extension, without the dot.
    pub fn of_extension(extension: &str) -> Option<Self> {
        extension.strip_prefix(EXTENSION)?.parse().ok()
    }
}

/// Eight lowercase hex digits.
impl fmt::Display for FilmId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:08x}", self.0)
    }
}

impl FromStr for FilmId {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let own = u32::from_str_radix(text, 16).map(Self);
        // One spelling, so an id and its file always find each other.
        own.ok().filter(|own| own.to_string() == text).ok_or("a film's id is eight hex digits")
    }
}

impl Serialize for FilmId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for FilmId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
    }
}

/// Films for the tests of the crates that work with them.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    use super::{Entry, Film, FilmId, Films, Place, Source};

    /// A picture in the upper right of the whole clip, twice as wide as high.
    pub fn picture(id: FilmId, title: &str) -> Film {
        Film {
            id,
            of: "beside/picture".to_owned(),
            title: title.to_owned(),
            on: true,
            round: 0,
            place: Place { x: 8_600, y: 1_700, height: 2_200 },
            size: [512, 256],
            shown: None,
            source: Source::Picture {},
        }
    }

    /// That one alone.
    pub fn picture_named(id: FilmId, title: &str) -> Films {
        Films { all: vec![Entry::Film(Box::new(picture(id, title)))], order: Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn ms(millis: i64) -> TimeSpan {
        TimeSpan::from_millis(millis)
    }

    fn film(id: u32, source: Source, shown: Option<[i64; 2]>) -> Film {
        Film {
            id: FilmId::from_u32(id),
            of: "beside/video".to_owned(),
            title: "friend".to_owned(),
            on: true,
            round: 0,
            place: Place { x: 8_200, y: 2_000, height: 3_000 },
            size: [1920, 1080],
            shown: shown.map(|shown| shown.map(ms)),
            source,
        }
    }

    const fn video(start: i64, length: i64) -> Source {
        Source::Video { start: TimeSpan::from_millis(start), length: TimeSpan::from_millis(length) }
    }

    /// The words of the file, which outlive this build.
    #[test]
    fn films_have_these_words_in_a_file_and_an_entry_with_others_is_kept_as_it_stands() {
        let own = json!({
            "all": [
                { "id": "3f9a2c71", "of": "beside/picture", "title": "Logo", "on": false,
                  "place": { "x": 8600, "y": 1700, "height": 2200 }, "size": [512, 256],
                  "source": { "picture": {} } },
                { "id": "007e55d2", "of": "beside/video", "title": "friend", "on": true, "round": 12,
                  "place": { "x": 8200, "y": 2000, "height": 3000 }, "size": [1920, 1080],
                  "shown": [20_000_000, 90_000_000],
                  "source": { "video": { "start": -12_500_000, "length": 600_000_000 } } },
                { "id": "00000009", "of": "beside/video", "title": "me", "on": true,
                  "place": { "x": 8200, "y": 2000, "height": 3000 }, "size": [1920, 1080],
                  "source": { "camera": { "pieces": [1, 2] } } },
                { "id": "0000000a", "of": "beside/picture", "title": "Logo", "on": true, "turned": 90,
                  "place": { "x": 8600, "y": 1700, "height": 2200 }, "size": [512, 256],
                  "source": { "picture": {} } },
                "a word"
            ],
            "order": ["mouse-overlay/pad", "3f9a2c71", "keyboard-overlay/keys", "007e55d2"]
        });
        let films: Films = serde_json::from_value(own.clone()).unwrap();
        let known: Vec<&Film> = films.iter().collect();
        let titles: Vec<&str> = known.iter().map(|film| film.title.as_str()).collect();
        assert_eq!(titles, ["Logo", "friend"], "another source or another word is a newer one's");
        assert_eq!((known[1].round, known[1].source), (12, video(-1_250, 60_000)));
        assert_eq!(known[1].shown, Some([ms(2_000), ms(9_000)]));
        let ids: Vec<String> = films.ids().map(|id| id.to_string()).collect();
        assert_eq!(ids, ["3f9a2c71", "007e55d2", "00000009", "0000000a"]);
        assert_eq!(serde_json::to_value(&films).unwrap(), own);
        // A cut keeps what it cannot read, and the first picture stands on every clip.
        let mut cut = films;
        cut.cut_to(ms(9_500), ms(1_000));
        assert_eq!(cut.ids().count(), 3);
        assert_eq!(cut.order, ["mouse-overlay/pad", "3f9a2c71", "keyboard-overlay/keys"]);
    }

    #[test]
    fn the_stack_is_the_users_order_with_drawings_below_and_films_above_what_it_does_not_name() {
        let entry = |id| Entry::Film(Box::new(film(id, Source::Picture {}, None)));
        let drawn = ["mouse/pad", "keys/keys"];
        for (order, stack) in [
            (&[][..], "mouse/pad keys/keys 00000001 00000002"),
            (&["00000002", "mouse/pad"], "keys/keys 00000002 mouse/pad 00000001"),
            (
                &["keys/keys", "gone/pad", "00000009", "mouse/pad"],
                "keys/keys mouse/pad 00000001 00000002",
            ),
            (
                &["00000002", "keys/keys", "00000001", "mouse/pad"],
                "00000002 keys/keys 00000001 mouse/pad",
            ),
        ] {
            let order = order.iter().map(|own| (*own).to_owned()).collect();
            let films = Films { all: vec![entry(1), entry(2)], order };
            let name = |over: &Over<'_>| match over {
                Over::Drawn(at) => drawn[*at].to_owned(),
                Over::Film(film) => film.id.to_string(),
            };
            let names: Vec<String> = films.stack(&drawn).iter().map(name).collect();
            assert_eq!(names.join(" "), stack, "{:?}", films.order);
        }
    }

    /// A new film lies over all others whatever the order names, and one that takes another's place takes its
    /// place in the stack too.
    #[test]
    fn a_new_film_lies_on_top_and_another_one_where_the_old_one_was() {
        let of = |id| film(id, Source::Picture {}, None);
        let mut films = Films::default();
        films.add(of(1));
        films.step(FilmId(1), &["mouse/pad"], false);
        films.add(of(2));
        let names = |films: &Films| {
            let name = |over: &Over<'_>| match over {
                Over::Drawn(_) => 0,
                Over::Film(film) => film.id.0,
            };
            films.stack(&["mouse/pad"]).iter().map(name).collect::<Vec<_>>()
        };
        assert_eq!(names(&films), [1, 0, 2]);
        assert!(films.replace(FilmId(1), of(3)));
        assert_eq!(names(&films), [3, 0, 2]);
        assert!(!films.replace(FilmId(1), of(4)), "it is gone");
        assert_eq!(names(&films), [3, 0, 2]);
    }

    #[test]
    fn a_film_shows_while_it_is_on_in_the_part_and_its_add_on_is_not_switched_off() {
        let of = |of: &str, own: Film| Entry::Film(Box::new(Film { of: of.to_owned(), ..own }));
        let picture = |id, shown| film(id, Source::Picture {}, shown);
        let films = Films {
            all: vec![
                of("beside/picture", picture(1, None)),
                of("beside/picture", Film { on: false, ..picture(2, None) }),
                of("beside/picture", picture(3, Some([0, 2_000]))),
                of("beside/picture", picture(4, Some([5_000, 6_000]))),
                of("other/logo", picture(5, None)),
            ],
            order: Vec::new(),
        };
        let shown = |part: [i64; 2], off: &str| -> Vec<u32> {
            films.shown(part.map(ms), |addon| addon == off).map(|film| film.id.0).collect()
        };
        assert_eq!(shown([0, 10_000], ""), [1, 3, 4, 5]);
        assert_eq!(shown([2_000, 5_000], ""), [1, 5], "a time's end is not in it");
        assert_eq!(shown([0, 10_000], "beside"), [5]);
    }

    #[test]
    fn the_mark_of_films_is_another_one_when_they_look_different_and_tells_no_title() {
        let logo = film(1, Source::Picture {}, None);
        let mark = |films: &[&Film], order: &[&str]| {
            let all = films.iter().map(|film| Entry::Film(Box::new((*film).clone()))).collect();
            let films = Films { all, order: order.iter().map(|own| (*own).to_owned()).collect() };
            films.mark(films.iter())
        };
        let own = mark(&[&logo], &[]);
        assert_eq!(own, "ba30f2cde8fd31ed", "a link of an earlier version is still up to date");
        assert_eq!(own, mark(&[&Film { title: "Logo".to_owned(), ..logo.clone() }], &[]));
        let place = Place { x: 8_201, ..logo.place };
        let others = [
            mark(&[&Film { place, ..logo.clone() }], &[]),
            mark(&[&Film { round: 1, ..logo.clone() }], &[]),
            mark(&[&Film { shown: Some([ms(0), ms(1)]), ..logo.clone() }], &[]),
            mark(&[&film(2, Source::Picture {}, None)], &[]),
            mark(&[&logo], &["00000001"]),
            mark(&[&logo, &logo], &[]),
        ];
        for (at, other) in others.iter().enumerate() {
            assert!(*other != own && !others[..at].contains(other), "{at}");
        }
    }

    #[test]
    fn a_films_file_has_its_id_in_its_ending_and_no_other_spelling_of_it() {
        let id = FilmId::from_u32(0x3f_9a2c);
        assert_eq!(id.extension(), "film-003f9a2c");
        assert_eq!(FilmId::of_extension("film-003f9a2c"), Some(id));
        for other in ["film-3f9a2c", "film-003F9A2C", "film-+03f9a2c", "film-", "mp4", "003f9a2c"] {
            assert_eq!(FilmId::of_extension(other), None, "{other}");
        }
    }

    /// Every film shows on the shorter clip what it showed at the same picture of the longer one.
    #[test]
    fn a_cut_moves_the_films_with_the_pictures_they_lie_over() {
        let films = [
            film(1, video(-1_000, 5_000), None),
            film(2, video(3_000, 5_000), Some([4_000, 9_000])),
            film(3, Source::Picture {}, Some([1_500, 6_000])),
            film(4, Source::Picture {}, None),
        ];
        let length = ms(10_000);
        // It lost nothing, its end, its start, both, and then its start once more.
        for cuts in
            [&[(0, 10_000)][..], &[(0, 5_000)], &[(3_500, 6_500)], &[(2_000, 3_000), (700, 900)]]
        {
            for film in &films {
                let (mut own, mut gone, mut now) = (film.clone(), TimeSpan::ZERO, length);
                for &(from, left) in cuts {
                    own.cut_to(ms(from), ms(left));
                    (gone, now) = (gone + ms(from), ms(left));
                }
                let before = film.shows_in(length).expect("it shows");
                let left = before.map(|at| (at - gone).clamp(TimeSpan::ZERO, now));
                let expected = (left[0] < left[1]).then_some(left);
                assert_eq!(own.shows_in(now), expected, "film {} after {cuts:?}", film.id);
                if let (Source::Video { start, .. }, Source::Video { start: was, .. }) =
                    (own.source, film.source)
                {
                    assert_eq!(start + gone, was, "its pictures stay with the clip's");
                }
            }
        }
    }

    #[test]
    fn a_film_of_which_a_cut_leaves_nothing_goes_and_so_does_its_place_in_the_stack() {
        let entry = |film| Entry::Film(Box::new(film));
        let mut films = Films {
            all: vec![
                entry(film(1, video(-1_000, 3_000), None)),
                entry(Film { on: false, ..film(2, video(-1_000, 3_001), None) }),
                entry(film(3, Source::Picture {}, Some([5_000, 6_000]))),
                entry(film(4, Source::Picture {}, Some([4_999, 6_000]))),
                // It has ended before the clip lets it show.
                entry(film(5, video(0, 3_000), Some([4_000, 5_000]))),
            ],
            order: ["00000003", "a/drawing", "00000002", "00000001"].map(str::to_owned).to_vec(),
        };
        films.cut_to(ms(2_000), ms(3_000));
        let ids: Vec<u32> = films.ids().map(|id| id.0).collect();
        assert_eq!(ids, [2, 4]);
        assert_eq!(films.order, ["a/drawing", "00000002"]);
    }
}
