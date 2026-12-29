//! The user's collections, which the app kept itself before the add-on [`ORGANISE`] did. They stay
//! where they were, so a Backspin from before the add-ons goes on with them, a clip takes its own
//! along wherever it goes, and there is nothing to take over.
//!
//! - **The definitions** are `collections.json` beside the settings: the user's own work like
//!   those, not a cache. The add-on has them as its saved value [`SHELF`], a map with `tree`, the
//!   file as it is. A damaged file moves aside (`bsp_store::json_file`), which the value says as
//!   `is_damaged`; one that cannot be read stays as it is, is never written over, and the value
//!   says why in `unread`.
//! - **Which of them a clip is in** by the user's hand stands in the clip's own file
//!   (`Sidecar::collections`). The add-on has it as its fact [`FILED`].
//! - **Which show only their own clips**, not those of the ones in them, the app kept with how its
//!   window stood. The add-on reads that list as its saved value [`ALONE`] until it saved one
//!   itself.
//!
//! The file is read each time it is asked for; an add-on asks once in its life.

use std::fmt;
use std::fs;
use std::io;
use std::path::PathBuf;

use backspin_contract::{Blob, decode, encode};
use bsp_i18n::t;
use bsp_model::clip::{ClipKind, Facet};
use bsp_model::collection::CollectionId;
use bsp_model::game::GameId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::json_file::{self, LoadNote};
use bsp_store::{AppPaths, atomic};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) const ORGANISE: &str = "organise";
const SHELF: &str = "Shelf";
const ALONE: &str = "Alone";
/// The name of the fact, as a clip has it.
pub(crate) const FILED: &str = "organise/filed";

/// The value of [`FILED`].
#[derive(Default, Serialize, Deserialize)]
struct Filed {
    collections: Vec<CollectionId>,
}

/// The collections a clip was put into, as the add-on reads them; nothing for a clip in none.
pub(crate) fn filed(own: &[CollectionId]) -> Option<(String, Blob)> {
    let fact = || Blob(encode(&Filed { collections: own.to_vec() }));
    (!own.is_empty()).then(|| (FILED.to_owned(), fact()))
}

/// The collections `fact` names, an empty one none.
pub(crate) fn of_fact(fact: &Blob) -> Result<Vec<CollectionId>, impl std::fmt::Display> {
    if fact.0.is_empty() {
        return Ok(Vec::new());
    }
    decode::<Filed>(&fact.0).map(|own| own.collections)
}

/// The two files of the module doc that are not a clip's.
pub(crate) struct Definitions {
    file: PathBuf,
    window: PathBuf,
}

impl Definitions {
    pub(crate) fn new(paths: &AppPaths) -> Self {
        let file = paths.config_dir().join("collections.json");
        Self { file, window: paths.ui_state_file() }
    }

    /// The saved value `name`: `None` for one that lies where every add-on's do.
    pub(crate) fn saved(&self, name: &str, own: impl FnOnce() -> Option<Blob>) -> Option<Blob> {
        match name {
            SHELF => self.shelf(),
            ALONE => own().or_else(|| self.alone()),
            _ => own(),
        }
    }

    fn shelf(&self) -> Option<Blob> {
        let read = json_file::load_json::<Stored>(&self.file);
        let value = match read.note {
            Some(LoadNote::Unreadable { error, .. }) => json!({ "unread": error }),
            Some(LoadNote::Corrupt { .. }) => json!({ "is_damaged": true }),
            Some(LoadNote::Repaired { .. }) | None if self.file.exists() => {
                json!({ "tree": read.value.0 })
            }
            Some(LoadNote::Repaired { .. }) | None => return None,
        };
        Some(Blob(encode(&value)))
    }

    fn alone(&self) -> Option<Blob> {
        #[derive(Deserialize)]
        struct Window {
            without_sub_collections: Vec<CollectionId>,
        }
        let window: Window = serde_json::from_slice(&fs::read(&self.window).ok()?).ok()?;
        Some(Blob(encode(&window.without_sub_collections)))
    }

    /// Writes the saved value `name` where the module doc says; `false` when it is none of these.
    pub(crate) fn save(&self, name: &str, value: &Blob) -> io::Result<bool> {
        #[derive(Deserialize)]
        struct Shelf {
            #[serde(default)]
            tree: Option<Stored>,
        }
        if name != SHELF {
            return Ok(false);
        }
        let not_mine = |error: String| io::Error::new(io::ErrorKind::InvalidData, error);
        let own: Shelf = decode(&value.0).map_err(|error| not_mine(error.to_string()))?;
        let Some(Stored(tree)) = own.tree else {
            return Err(not_mine("there are no collections in it".to_owned()));
        };
        // A file that cannot be read is somebody's work still.
        let written = match fs::read(&self.file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => atomic::write_json(&self.file, &tree),
        };
        written.map(|()| true).map_err(|error| io::Error::other(NotSaved(error)))
    }
}

/// The user's collections were not written: in the words for them, which the user reads.
#[derive(Debug)]
pub(crate) struct NotSaved(io::Error);

impl fmt::Display for NotSaved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&t!("shelf.not_saved", error = self.0.to_string()))
    }
}

impl std::error::Error for NotSaved {}

/// The file as it is, once it is one that every Backspin reads ([`Shape`]).
#[derive(Default, Deserialize)]
#[serde(try_from = "Value")]
struct Stored(Value);

impl TryFrom<Value> for Stored {
    type Error = serde_json::Error;

    fn try_from(value: Value) -> Result<Self, Self::Error> {
        Shape::deserialize(&value).map(|_| Self(value))
    }
}

/// What the file must be like. Fields it does not name are somebody else's news and stay.
#[derive(Deserialize)]
#[expect(dead_code, reason = "reading it is the check")]
struct Shape {
    #[serde(default)]
    collections: Vec<Collection>,
}

#[derive(Deserialize)]
#[expect(dead_code, reason = "reading it is the check")]
struct Collection {
    id: CollectionId,
    name: String,
    #[serde(default)]
    parent: Option<CollectionId>,
    #[serde(default)]
    filter: Option<Filter>,
    #[serde(default)]
    used: Option<WallTime>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Filter {
    games: Vec<GameId>,
    events: Vec<EventRule>,
    tags: Option<TagRule>,
    saved_as: Vec<ClipKind>,
    favourite: Option<bool>,
    facets: Vec<Facet>,
    created: Option<DateRule>,
    duration: Option<SpanRule>,
    title: Option<String>,
    places: Vec<PlaceKind>,
}

#[derive(Deserialize)]
#[expect(dead_code, reason = "reading it is the check")]
struct EventRule {
    kind: String,
    #[serde(default)]
    at_least: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
#[expect(dead_code, reason = "reading it is the check")]
enum TagRule {
    AnyOf(Vec<String>),
    AllOf(Vec<String>),
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
#[expect(dead_code, reason = "reading it is the check")]
enum DateRule {
    Between { from: Option<WallTime>, until: Option<WallTime> },
    LastDays(u32),
}

#[derive(Deserialize)]
#[expect(dead_code, reason = "reading it is the check")]
struct SpanRule {
    #[serde(default)]
    min: Option<TimeSpan>,
    #[serde(default)]
    max: Option<TimeSpan>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum PlaceKind {
    ThisPcOnly,
    AlsoCopied,
    OnlyCopy,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn read(own: &Definitions) -> Option<Value> {
        own.saved(SHELF, || None).map(|value| decode(&value.0).unwrap())
    }

    fn shelf(tree: &Value) -> Blob {
        Blob(encode(&json!({ "tree": tree })))
    }

    const FULL: &str = r#"{"version":1,"collections":[
        {"id":"0000000000000000000000000000000a","name":"Best","used":1794000000000,
         "filter":{"games":["cs2"],"events":[{"kind":"kill","at_least":3}],
            "tags":{"any_of":["ace"]},"saved_as":["auto"],"favourite":true,
            "facets":[{"kind":"map","value":"Mirage"}],"created":{"last_days":90},
            "duration":{"min":10000},"title":"ace","places":["this_pc_only"]}},
        {"id":"0000000000000000000000000000000b","name":"Old",
         "parent":"0000000000000000000000000000000a",
         "filter":{"created":{"between":{"from":1,"until":null}}}}]}"#;

    #[test]
    fn the_definitions_stay_in_the_apps_own_file_with_all_they_hold() {
        let scratch = Scratch::new("collections");
        let own = Definitions::new(&scratch.paths);
        assert_eq!(read(&own), None, "there are none yet");
        atomic::write(&own.file, FULL.as_bytes()).unwrap();
        let full: Value = serde_json::from_str(FULL).unwrap();
        let tree = read(&own).unwrap()["tree"].clone();
        assert_eq!(tree, full);

        assert!(own.save(SHELF, &shelf(&tree)).unwrap());
        let written: Value = serde_json::from_slice(&fs::read(&own.file).unwrap()).unwrap();
        assert_eq!(written, full);
        assert!(!own.save("Else", &Blob::default()).unwrap(), "any other lies elsewhere");
        let odd = json!({ "collections": [{ "name": "without an id" }] });
        assert!(own.save(SHELF, &shelf(&odd)).is_err(), "nothing an older Backspin trips over");
        assert_eq!(read(&own).unwrap()["tree"], full);
    }

    #[test]
    fn a_damaged_file_moves_aside_and_one_nobody_can_read_is_never_written_over() {
        let scratch = Scratch::new("collections-damaged");
        let own = Definitions::new(&scratch.paths);
        for (n, damaged) in ["{ damaged", r#"{"collections":[{"id":"x"}]}"#].iter().enumerate() {
            atomic::write(&own.file, damaged.as_bytes()).unwrap();
            assert_eq!(read(&own), Some(json!({ "is_damaged": true })));
            let aside = own.file.with_file_name(format!("collections.json.corrupt-{}", n + 1));
            assert_eq!(fs::read(aside).unwrap(), damaged.as_bytes());
            assert_eq!(read(&own), None, "said once");
        }
        // A folder of that name cannot be read as a file.
        fs::create_dir_all(&own.file).unwrap();
        assert!(read(&own).unwrap()["unread"].is_string());
        assert!(own.save(SHELF, &shelf(&json!({ "collections": [] }))).is_err());
        assert!(own.file.is_dir());
    }

    #[test]
    fn what_showed_only_its_own_clips_goes_on_until_the_user_changes_it() {
        let scratch = Scratch::new("collections-alone");
        let own = Definitions::new(&scratch.paths);
        assert_eq!(own.saved(ALONE, || None), None);
        let window = r#"{"collections_rail":false,"without_sub_collections":["0a"]}"#;
        atomic::write(&own.window, window.as_bytes()).unwrap();
        let ids = own.saved(ALONE, || None).unwrap();
        let ids: Vec<CollectionId> = decode(&ids.0).unwrap();
        assert_eq!(ids, [CollectionId::from_u128(10)]);
        let mine = Blob(vec![1]);
        assert_eq!(own.saved(ALONE, || Some(mine.clone())), Some(mine));
    }

    #[test]
    fn a_clip_says_which_ones_it_is_in() {
        assert_eq!(filed(&[]), None);
        let ids = [CollectionId::from_u128(10), CollectionId::from_u128(11)];
        let (name, fact) = filed(&ids).unwrap();
        assert_eq!(name, FILED);
        assert_eq!(of_fact(&fact).ok().unwrap(), ids);
        assert_eq!(of_fact(&Blob::default()).ok().unwrap(), []);
        assert!(of_fact(&Blob(vec![0xC1])).is_err());
    }
}
