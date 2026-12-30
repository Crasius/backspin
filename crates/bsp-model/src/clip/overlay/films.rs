//! The pictures and videos the user laid over a clip ([`Films`]): what each one is, where it stands, when it
//! shows and who lies over whom.
//!
//! - **Its file** lies beside the clip's video as `<stem>.film-<id>` ([`FilmId::extension`]), in the
//!   clip's own right: what the user chose may move or go. The library carries it with the clip
//!   (`bsp_store::library::films`). An entry whose file is missing is a state and no error: a clip on
//!   another PC has its entries and none of its films' files.
//! - **Times** are the clip's, from its first picture. A film may begin before the clip and end after it.
//!   Whoever cuts from the clip moves them along ([`crate::clip::Sidecar::cut_to`]).
//! - **A place** is a layer's ([`Place`]); the width follows from the film's own size.
//! - **One stack** ([`Films::order`]) of films, by their ids, and drawn layers, by their
//!   `<add-on>/<contribution>`, the lowest first. What it does not name: drawn layers below, films above
//!   them in the order of [`Films::all`].
//! - **An entry this build does not know every word of** is a newer Backspin's ([`Entry::Unknown`]). It is
//!   kept as it stands, also through a cut, whose times it then has from before.
//! - **No word about its sound:** a film is silent. One a later version gives a sound says so.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::Place;
use crate::time::TimeSpan;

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
    pub const fn from_u32(raw: u32) -> Self {
        Self(raw)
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
