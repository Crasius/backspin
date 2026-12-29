//! The table of the invented clips and the collections they lie in.

use serde::Deserialize;

/// A clip in short.
#[derive(Debug, Deserialize)]
pub(crate) struct Clip {
    pub(crate) game: String,
    pub(crate) game_name: String,
    /// How it was saved, as a sidecar says it.
    pub(crate) kind: String,
    /// When it began.
    pub(crate) minutes_ago: i64,
    pub(crate) length_ms: i64,
    pub(crate) title: String,
    pub(crate) favourite: bool,
    pub(crate) tags: Vec<String>,
    pub(crate) moments: Vec<Moment>,
    /// Kind and value of what the game said of its session.
    pub(crate) facets: Vec<(String, String)>,
    /// The collections it was put into by hand, by their names.
    pub(crate) collections: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Moment {
    pub(crate) kind: String,
    pub(crate) at_ms: i64,
    #[serde(default)]
    pub(crate) value: Option<u32>,
}

/// Every clip, the oldest first.
#[expect(clippy::expect_used, reason = "the file is built in, and a test reads it")]
pub(crate) fn all() -> Vec<Clip> {
    serde_json::from_str(include_str!("clips.json")).expect("clips.json is a table of clips")
}

/// `collections.json` as Backspin keeps it: one with rules in another, and two filled by hand.
pub(crate) const COLLECTIONS: &str = include_str!("collections.json");

/// The ids the collections have in [`COLLECTIONS`].
pub(crate) fn ids(names: &[String]) -> Vec<String> {
    let known: serde_json::Value = serde_json::from_str(COLLECTIONS).unwrap_or_default();
    let known = known["collections"].as_array().cloned().unwrap_or_default();
    let id = |name: &String| {
        let own = known.iter().find(|own| own["name"] == **name)?;
        Some(own["id"].as_str()?.to_owned())
    };
    names.iter().filter_map(id).collect()
}
