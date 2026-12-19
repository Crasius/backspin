//! The facts of a clip's game session that the library filters by (`Sidecar::facets`): the mode
//! and the map of a Counter-Strike 2 match, the scenario of a KovaaK's run. The game's own source
//! states each one and the recorder writes it when it saves the clip; `docs/games.md` lists per
//! game which facets are written and from which source.
//!
//! - **One value per kind.** A clip holds at most one [`Facet`] of each [`FacetKind`], in the
//!   kinds' order ([`cleaned`]).
//! - **One spelling** ([`Facet::new`]): the source's own word, trimmed, without control
//!   characters, at most [`MAX_FACET_CHARS`] characters, its case kept; an empty value is no
//!   facet. Two clips belong to one filter entry when their values are equal.
//! - **Files of a newer build.** A facet whose kind this build does not know is skipped when a
//!   sidecar loads, so a new kind never makes a clip unreadable; this build drops it when it
//!   rewrites the file, as a reader of an older sidecar version drops the fields it does not know.
//! - **Clips from before the facets** carry none in their file. Where their sidecar states a
//!   fact exactly anyway, [`Sidecar::facet`] reads it from there: the scenario of a highscore's
//!   clip from the title its source gave it ([`scenario_of_title`]). Such a clip is known by a
//!   marker of the id those files gave a highscore (`super::legacy`); a game that declares a
//!   run of its own writes the facet. So the library asks `Sidecar::facet` and never reads the
//!   list itself.

use std::path::Path;

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize};

use crate::clip::{ClipKind, Sidecar, file_game, file_title, legacy};

/// The longest value in characters (our own limit: the longest KovaaK's scenario name in a
/// real stats folder had 52 characters \[measured\], and a filter row stays one line).
pub const MAX_FACET_CHARS: usize = 80;

/// What a facet tells of the session (module doc). The order is the one the library lists the
/// kinds in ([`FacetKind::ALL`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FacetKind {
    /// The game mode of the match ("Wingman", "Deathmatch").
    Mode,
    /// The map of the match (`de_mirage`).
    Map,
    /// What the run played (a KovaaK's scenario, `VT FlyTS Advanced S5`; an Aim Lab task,
    /// `VT MiniTS VALORANT`).
    Scenario,
}

impl FacetKind {
    /// Every kind, in the order the library lists them.
    pub const ALL: [Self; 3] = [Self::Mode, Self::Map, Self::Scenario];

    /// "Mode", "Map": one value, the heading of a filter and the label of a clip's detail.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mode => "Mode",
            Self::Map => "Map",
            Self::Scenario => "Scenario",
        }
    }

    /// "Modes", "Maps": every value of the kind ("All maps").
    pub const fn plural(self) -> &'static str {
        match self {
            Self::Mode => "Modes",
            Self::Map => "Maps",
            Self::Scenario => "Scenarios",
        }
    }
}

/// One fact of a clip's session (module doc).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Facet {
    pub kind: FacetKind,
    /// The source's own word in its one spelling ([`Facet::new`]).
    pub value: String,
}

impl Facet {
    /// The facet of `kind` with `raw` in its one spelling (module doc); `None` when nothing of
    /// `raw` is left.
    pub fn new(kind: FacetKind, raw: &str) -> Option<Self> {
        let kept = raw.chars().filter(|ch| !ch.is_control());
        let value: String =
            kept.skip_while(|ch| ch.is_whitespace()).take(MAX_FACET_CHARS).collect();
        let value = value.trim_end();
        (!value.is_empty()).then(|| Self { kind, value: value.to_owned() })
    }
}

/// `facets` as a clip holds them: each value in its one spelling, the first of each kind, in the
/// kinds' order (module doc, One value per kind). What a list becomes before it is written and
/// after it is read; a hand-edited sidecar may hold anything.
pub fn cleaned(facets: impl IntoIterator<Item = Facet>) -> Vec<Facet> {
    let mut clean: Vec<Facet> = Vec::with_capacity(FacetKind::ALL.len());
    for facet in facets {
        let new_kind = clean.iter().all(|held| held.kind != facet.kind);
        if let Some(facet) = Facet::new(facet.kind, &facet.value).filter(|_| new_kind) {
            clean.push(facet);
        }
    }
    clean.sort_by_key(|facet| facet.kind);
    clean
}

/// Reads a sidecar's facet list: the entries this build knows, [`cleaned`]; every other entry is
/// skipped (module doc, Files of a newer build).
pub(super) fn read_list<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Facet>, D::Error> {
    /// One entry of the list: a facet this build reads, or anything else.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Known(Facet),
        Other(IgnoredAny),
    }
    let entries = Vec::<Entry>::deserialize(deserializer)?;
    Ok(cleaned(entries.into_iter().filter_map(|entry| match entry {
        Entry::Known(facet) => Some(facet),
        Entry::Other(_) => None,
    })))
}

/// The facet of `kind` that `sidecar` states without holding it in its list (module doc, Clips
/// from before the facets). `video_path` is the clip's file: its name tells whether the title is
/// still the one the source gave ([`title_is_the_sources`]).
pub(super) fn stated<'a>(
    sidecar: &'a Sidecar,
    kind: FacetKind,
    video_path: &Path,
) -> Option<&'a str> {
    if kind != FacetKind::Scenario {
        return None;
    }
    let title = sidecar.title.as_deref()?;
    let named_by_source = matches!(sidecar.kind, ClipKind::Auto | ClipKind::Manual)
        && sidecar.markers.iter().any(|marker| marker.kind == legacy::HIGHSCORE)
        && title_is_the_sources(sidecar, title, video_path);
    scenario_of_title(title).filter(|_| named_by_source)
}

/// The scenario of a highscore's title, `<scenario> - <whole points>` (for example `VT FlyTS
/// Advanced S5 - 541`); `None` for a title of another form. The scenario itself may hold ` - `, so
/// the points are what follows the last one.
pub fn scenario_of_title(title: &str) -> Option<&str> {
    let (scenario, points) = title.rsplit_once(" - ")?;
    let digits = points.strip_prefix('-').unwrap_or(points);
    let whole = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    let scenario = scenario.trim();
    (whole && !scenario.is_empty()).then_some(scenario)
}

/// Whether `title` is still the one the clip was saved with: the user's rename sets the title
/// and renames the file to the title alone (`bsp_store::library::rename`), while a clip's first
/// name is `<game> <yyyy-mm-dd hh-mm-ss> <title>` (`clip_file_stem`), with ` (n)` after it when
/// that name was taken. A file whose name is not of that first form may have any title, so its
/// title states nothing.
fn title_is_the_sources(sidecar: &Sidecar, title: &str, video_path: &Path) -> bool {
    let Some(stem) = video_path.file_stem().and_then(|stem| stem.to_str()) else { return false };
    let game = file_game(&sidecar.game_name);
    let after_game = stem.strip_prefix(game.as_str()).and_then(|rest| rest.strip_prefix(' '));
    let Some((stamp, named)) = after_game.and_then(|rest| rest.split_at_checked(STAMP.len()))
    else {
        return false;
    };
    let stamped = stamp.bytes().zip(STAMP.bytes()).all(|(have, form)| match form {
        b'0' => have.is_ascii_digit(),
        mark => have == mark,
    });
    let what = file_title(title);
    let numbered = |rest: &str| {
        let number = rest.strip_prefix(" (").and_then(|rest| rest.strip_suffix(')'));
        number.is_some_and(|n| !n.is_empty() && n.bytes().all(|byte| byte.is_ascii_digit()))
    };
    let Some(rest) = named.strip_prefix(' ').and_then(|named| named.strip_prefix(what.as_str()))
    else {
        return false;
    };
    stamped && (rest.is_empty() || numbered(rest))
}

/// The form of the time in a clip's first file name, a `0` for each digit.
const STAMP: &str = "0000-00-00 00-00-00";

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::clip::clip_file_stem;
    use crate::clip::test_markers::marker;
    use crate::time::WallTime;

    fn facet(kind: FacetKind, value: &str) -> Facet {
        Facet { kind, value: value.to_owned() }
    }

    /// A sidecar of version 2 as the recorder wrote it before the facets, with `rest` appended
    /// to its fields (`,"facets":[...]`).
    fn sidecar_json(rest: &str) -> String {
        format!(
            r#"{{"version":2,"id":"00000000000000000000000000000007","game":"kovaaks",
            "game_name":"KovaaK's","kind":"auto","created":1794000615250,"duration":710000000,
            "video":{{"codec":"av1","width":2560,"height":1440,"frame_rate":{{"num":144,"den":1}},
            "bitrate":100000000}},
            "markers":[{{"kind":"highscore","run":600000000,"at":650000000,"source":"game_api",
            "confidence":100}}],"title":"VT FlyTS Advanced S5 - 541"{rest}}}"#
        )
    }

    fn sidecar(rest: &str) -> Sidecar {
        serde_json::from_str(&sidecar_json(rest)).unwrap()
    }

    #[test]
    fn a_value_has_one_spelling_and_an_empty_one_is_no_facet() {
        let rows = [
            ("de_mirage", Some("de_mirage")),
            ("  VT FlyTS Advanced S5 \n", Some("VT FlyTS Advanced S5")),
            ("Arms\u{7} Race", Some("Arms Race")),
            ("workshop/3070244931/aim_map", Some("workshop/3070244931/aim_map")),
            ("   ", None),
            ("\u{0}\t", None),
            ("", None),
        ];
        for (raw, expected) in rows {
            let value = Facet::new(FacetKind::Map, raw).map(|facet| facet.value);
            assert_eq!(value.as_deref(), expected, "{raw:?}");
        }
        let long = Facet::new(FacetKind::Scenario, &format!(" {} tail", "ü".repeat(79))).unwrap();
        assert_eq!(long.value, "ü".repeat(79), "cut at the limit, no space left at the cut");
        assert_eq!(Facet::new(FacetKind::Mode, &"x".repeat(200)).unwrap().value.len(), 80);
    }

    #[test]
    fn a_clip_holds_the_first_facet_of_each_kind_in_the_kinds_order() {
        let listed = [
            facet(FacetKind::Scenario, " Popcorn "),
            facet(FacetKind::Map, ""),
            facet(FacetKind::Map, "de_nuke"),
            facet(FacetKind::Mode, "Wingman"),
            facet(FacetKind::Map, "de_mirage"),
        ];
        let expected = [
            facet(FacetKind::Mode, "Wingman"),
            facet(FacetKind::Map, "de_nuke"),
            facet(FacetKind::Scenario, "Popcorn"),
        ];
        assert_eq!(cleaned(listed), expected, "an empty value does not take its kind's place");
        assert_eq!(cleaned([]), []);
    }

    /// The names in sidecars and the words on the page; the list's order is the kinds' order.
    #[test]
    fn kinds_are_stored_by_stable_words_and_listed_in_one_order() {
        let words: Vec<String> =
            FacetKind::ALL.iter().map(|kind| serde_json::to_string(kind).unwrap()).collect();
        assert_eq!(words, [r#""mode""#, r#""map""#, r#""scenario""#]);
        let labels: Vec<(&str, &str)> =
            FacetKind::ALL.iter().map(|kind| (kind.label(), kind.plural())).collect();
        assert_eq!(labels, [("Mode", "Modes"), ("Map", "Maps"), ("Scenario", "Scenarios")]);
        let mut sorted = FacetKind::ALL;
        sorted.sort();
        assert_eq!(sorted, FacetKind::ALL);
    }

    /// The three files a build meets: one from before the facets, its own, and a newer build's.
    #[test]
    fn old_files_load_without_facets_new_ones_round_trip_and_unknown_kinds_are_skipped() {
        let old = sidecar("");
        assert_eq!(old.facets, []);
        let rewritten = serde_json::to_string(&old).unwrap();
        assert!(!rewritten.contains("facets"), "a clip without facets keeps its shape");

        let facets = vec![facet(FacetKind::Mode, "Wingman"), facet(FacetKind::Map, "de_vertigo")];
        let new = Sidecar { facets, ..old };
        let json = serde_json::to_string(&new).unwrap();
        let stored =
            r#""facets":[{"kind":"mode","value":"Wingman"},{"kind":"map","value":"de_vertigo"}]"#;
        assert!(json.contains(stored), "{json}");
        assert_eq!(serde_json::from_str::<Sidecar>(&json).unwrap(), new);

        let newer = sidecar(
            r#","facets":[{"kind":"champion","value":"Ahri"},{"kind":"map","value":" de_nuke "},
            {"kind":"map","value":"de_mirage"},{"kind":"mode","value":7},"ranked",
            {"kind":"mode","value":"Casual","since":3}]"#,
        );
        let known = [facet(FacetKind::Mode, "Casual"), facet(FacetKind::Map, "de_nuke")];
        assert_eq!(newer.facets, known, "what this build reads, cleaned");
        assert!(serde_json::from_str::<Sidecar>(&sidecar_json(r#","facets":{}"#)).is_err());
    }

    /// The file a clip of `sidecar` is first saved as, in `dir`.
    fn first_path(sidecar: &Sidecar) -> PathBuf {
        let local = WallTime::from_unix_millis(1_794_000_615_250);
        let title = sidecar.title.as_deref();
        let marked = (sidecar.markers.as_slice(), sidecar.kinds.as_slice());
        let stem = clip_file_stem(&sidecar.game_name, local, sidecar.kind, title, marked);
        PathBuf::from(r"C:\Videos\Backspin\kovaaks").join(format!("{stem}.mp4"))
    }

    /// A highscore's clip from before the facets states its scenario by its title while the file
    /// still has its first name; the user's rename takes that away, whatever form the new title
    /// has.
    #[test]
    fn a_highscore_clip_from_before_states_its_scenario_until_the_owner_renames_it() {
        let old = sidecar("");
        let path = first_path(&old);
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("KovaaK's 2026-11-06 21-30-15 VT FlyTS Advanced S5 - 541.mp4")
        );
        assert_eq!(old.facet(FacetKind::Scenario, &path), Some("VT FlyTS Advanced S5"));
        assert_eq!(old.facet(FacetKind::Map, &path), None);
        let shown: Vec<(FacetKind, &str)> = old.shown_facets(&path).collect();
        assert_eq!(shown, [(FacetKind::Scenario, "VT FlyTS Advanced S5")]);
        let second =
            path.with_file_name("KovaaK's 2026-11-06 21-30-15 VT FlyTS Advanced S5 - 541 (2).mp4");
        assert_eq!(old.facet(FacetKind::Scenario, &second), Some("VT FlyTS Advanced S5"));

        // The rename: the title and the file's name are the user's words.
        let mut renamed = old.clone();
        renamed.title = Some("My best - 541".to_owned());
        let renamed_path = path.with_file_name("My best - 541.mp4");
        assert_eq!(renamed.facet(FacetKind::Scenario, &renamed_path), None);
        assert_eq!(renamed.shown_facets(&renamed_path).count(), 0);
        // A file moved or renamed outside the app proves nothing about the title either.
        assert_eq!(old.facet(FacetKind::Scenario, &path.with_file_name("clip.mp4")), None);
        let wrong_time =
            path.with_file_name("KovaaK's 2026-11-06 21h30 VT FlyTS Advanced S5 - 541.mp4");
        assert_eq!(old.facet(FacetKind::Scenario, &wrong_time), None);

        // Without a highscore the title is no source's, and a recording keeps its own name.
        let mut plain = old.clone();
        plain.keep_markers(Vec::new());
        assert_eq!(plain.facet(FacetKind::Scenario, &first_path(&plain)), None);
        let mut recording = old.clone();
        recording.kind = ClipKind::Recording;
        assert_eq!(recording.facet(FacetKind::Scenario, &path), None);
    }

    /// What the file holds goes first, renamed or not: the recorder wrote it from the source.
    #[test]
    fn a_stored_facet_is_shown_whatever_the_title_says() {
        let mut clip = sidecar(r#","facets":[{"kind":"scenario","value":"Popcorn"}]"#);
        let path = first_path(&clip);
        assert_eq!(clip.facet(FacetKind::Scenario, &path), Some("Popcorn"));
        clip.title = Some("Renamed".to_owned());
        assert_eq!(clip.facet(FacetKind::Scenario, Path::new("Renamed.mp4")), Some("Popcorn"));
        let mut cs2 = Sidecar {
            facets: vec![facet(FacetKind::Mode, "Wingman"), facet(FacetKind::Map, "de_nuke")],
            ..clip
        };
        cs2.keep_markers(vec![marker("headshot")]);
        let shown: Vec<(FacetKind, &str)> = cs2.shown_facets(Path::new("a.mp4")).collect();
        assert_eq!(shown, [(FacetKind::Mode, "Wingman"), (FacetKind::Map, "de_nuke")]);
    }

    #[test]
    fn a_highscore_title_names_its_scenario_before_the_last_hyphen_and_whole_points() {
        let rows = [
            ("VT FlyTS Advanced S5 - 541", Some("VT FlyTS Advanced S5")),
            ("1w4ts - reload - 97", Some("1w4ts - reload")),
            ("Negative Score - -12", Some("Negative Score")),
            ("VT FlyTS Advanced S5 - 541.6", None),
            ("VT FlyTS Advanced S5 - new best", None),
            ("VT FlyTS Advanced S5", None),
            (" - 541", None),
            ("A - ", None),
            ("A - -", None),
        ];
        for (title, expected) in rows {
            assert_eq!(scenario_of_title(title), expected, "{title:?}");
        }
    }
}
