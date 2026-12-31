//! Label files and the matching of detected events to labels (rule `detect`, DT-06).
//!
//! One JSON file per clip in the dataset's `labels/` folder (`docs/architecture.md`, Detection),
//! named after the clip's file stem. A label marked `ignore` is a moment the review left
//! undecided (its note says why): a detection of it is neither a hit nor a false alarm. A label
//! marked `watched` is a banner of a teammate the dead player watches: not the player's event,
//! so the detector must drop it (`bsp_detect::dead`); a detection of it is a leak, counted as a
//! detection without a match. Banners that began before the window need no label: the run's
//! warm-up drops their events.
//!
//! Matching pairs a detection with a label of the same kind within the tolerance, nearest pairs
//! first, each label and each detection at most once; so a detector that fires twice on one
//! banner gets one hit and one false alarm.
//!
//! A label's `kind` is a moment its game declares (`bsp_games`); a label file that names another
//! id, or a streak, which no report row counts, is refused when it loads
//! ([`LabelFile::resolve`]), so a typo never turns into a label nothing matches. A label written before the kinds were declared may flag a headshot kill as
//! `{"kind": "kill", "headshot": true}`; it reads as the id `headshot`, so it loads for a game
//! that declares that kind and is refused, naming `headshot`, for one that does not.
//!
//! **Scored kinds**. The review tells a kill from an assist but not always a headshot
//! from a kill, so a run scores a kind together with the kinds that count as it
//! ([`scored_kind`]: the end of its `counts_as` chain): a headshot's label and detection both
//! count as a kill's. The report has one row per such kind its game declares
//! ([`scored_kinds`]).
//!
//! A label's and a detection's `time_s` are the banner's: what the review read and what the
//! rule saw. The game shows a kill's banner after the banners before it, so the kill itself can
//! lie seconds earlier; a label may carry that moment as `kill_s`, read from the frames, and a
//! detection carries the time the detector gave its event as `kill_s` (the kill marker's, or
//! the banner's without one). The matching stays on the banners; the report compares the two
//! `kill_s` of each hit (`crate::report`).

use bsp_model::event::{EventDef, Role, find};
use serde::{Deserialize, Serialize};

use crate::numbers::{Numbers, Payload};

/// `labels/<clip stem>.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelFile {
    /// The clip's file name.
    pub clip: String,
    /// The labelled window `[start, end]` in seconds from the clip's start.
    pub window_s: [f64; 2],
    pub events: Vec<Label>,
    /// What the game pushed, for a profile that reads numbers (`crate::numbers`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub payloads: Vec<Payload>,
    /// The numbers the review read off the frames, for the same.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<Numbers>,
}

impl LabelFile {
    /// Refuses the file when a label's kind is none of `declared`, the kinds of the profile's
    /// game, or is a streak, which no report row counts, naming the first such label; else
    /// gives every label its scored kind (module doc).
    pub fn resolve(&mut self, declared: &[&'static EventDef]) -> Result<(), String> {
        for label in &mut self.events {
            let at = |reason: &str| {
                format!("the label at {:.1} s: `{}` {reason}", label.time_s, label.kind)
            };
            match find(declared, &label.kind) {
                None => return Err(at("is no kind its game declares")),
                Some(def) if def.role != Role::Moment => {
                    return Err(at(
                        "is a streak, counted from the moments and never an event of its own",
                    ));
                }
                Some(_) => {}
            }
            label.kind = scored_kind(declared, &label.kind).to_owned();
        }
        Ok(())
    }
}

/// The kind `id` is scored as among `declared`: the last kind of its `counts_as` chain, or
/// itself (module doc, Scored kinds).
pub fn scored_kind<'a>(declared: &[&'static EventDef], id: &'a str) -> &'a str {
    let def = find(declared, id);
    def.and_then(|def| def.ancestors(declared).last()).map_or(id, |root| root.id)
}

/// The kinds a run reports, in the order their game declares them: every moment that counts as
/// no other kind.
pub fn scored_kinds(declared: &[&'static EventDef]) -> Vec<&'static str> {
    let own = |def: &&&'static EventDef| {
        def.role == Role::Moment && scored_kind(declared, def.id) == def.id
    };
    declared.iter().filter(own).map(|def| def.id).collect()
}

/// One labelled event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "LabelText")]
pub struct Label {
    /// The id of its kind (`kill`, `assist`, `revive`); after [`LabelFile::resolve`], its
    /// scored kind.
    pub kind: String,
    /// When the banner is first readable, seconds from the clip's start.
    pub time_s: f64,
    /// When the kill happened (the first frame of the marker around the crosshair), where the
    /// review read it; seconds from the clip's start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kill_s: Option<f64>,
    /// Who labelled it: the name of the review or the person.
    pub source: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ignore: bool,
    /// A watched teammate's banner (module doc).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub watched: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// A label as a file holds it: [`Label`]'s fields and the `headshot` flag of the old shape
/// (module doc).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LabelText {
    kind: String,
    #[serde(default)]
    headshot: bool,
    time_s: f64,
    #[serde(default)]
    kill_s: Option<f64>,
    source: String,
    #[serde(default)]
    ignore: bool,
    #[serde(default)]
    watched: bool,
    #[serde(default)]
    note: String,
}

impl TryFrom<LabelText> for Label {
    type Error = String;

    fn try_from(text: LabelText) -> Result<Self, String> {
        let kind = match (text.kind.as_str(), text.headshot) {
            (_, false) => text.kind,
            ("kill", true) => "headshot".to_owned(),
            (other, true) => return Err(format!("`{other}` flagged a headshot; only a kill is")),
        };
        Ok(Self {
            kind,
            time_s: text.time_s,
            kill_s: text.kill_s,
            source: text.source,
            ignore: text.ignore,
            watched: text.watched,
            note: text.note,
        })
    }
}

/// A detected event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Detection {
    /// Its scored kind, a headshot's as a kill's (module doc, Scored kinds).
    pub kind: String,
    /// When the event's banner was first seen.
    pub time_s: f64,
    /// The time the event carries: its kill marker's, else the banner's.
    pub kill_s: f64,
    pub confidence: u8,
}

/// The outcome of matching one clip.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Matching {
    /// `(label, detection)` index pairs.
    pub hits: Vec<(usize, usize)>,
    /// Labels without a detection (not counting ignored and watched ones).
    pub misses: Vec<usize>,
    /// Detections without a label.
    pub false_alarms: Vec<usize>,
    /// Detections of ignored labels.
    pub ignored: Vec<usize>,
    /// Detections of watched labels.
    pub watched: Vec<usize>,
}

/// Matches `detections` to `labels` within `tolerance_s`.
pub fn match_events(labels: &[Label], detections: &[Detection], tolerance_s: f64) -> Matching {
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (l, label) in labels.iter().enumerate() {
        for (d, det) in detections.iter().enumerate() {
            let distance = (label.time_s - det.time_s).abs();
            if det.kind == label.kind && distance <= tolerance_s {
                pairs.push((distance, l, d));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut label_used = vec![false; labels.len()];
    let mut detection_used = vec![false; detections.len()];
    let mut matching = Matching::default();
    for (_, l, d) in pairs {
        let free = !label_used.get(l).copied().unwrap_or(true)
            && !detection_used.get(d).copied().unwrap_or(true);
        if !free {
            continue;
        }
        if let (Some(lu), Some(du)) = (label_used.get_mut(l), detection_used.get_mut(d)) {
            (*lu, *du) = (true, true);
        }
        match labels.get(l) {
            Some(label) if label.ignore => matching.ignored.push(d),
            Some(label) if label.watched => matching.watched.push(d),
            _ => matching.hits.push((l, d)),
        }
    }
    matching.misses = (0..labels.len())
        .filter(|&l| {
            !label_used.get(l).copied().unwrap_or(false)
                && !labels.get(l).is_some_and(|x| x.ignore || x.watched)
        })
        .collect();
    matching.false_alarms = (0..detections.len())
        .filter(|&d| !detection_used.get(d).copied().unwrap_or(false))
        .collect();
    matching.hits.sort_unstable();
    matching
}

#[cfg(test)]
mod tests {
    use super::*;

    const KILL: &str = "kill";
    const ASSIST: &str = "assist";

    fn label(kind: &str, time_s: f64, ignore: bool) -> Label {
        Label {
            kind: kind.to_owned(),
            time_s,
            kill_s: None,
            source: String::new(),
            ignore,
            watched: false,
            note: String::new(),
        }
    }

    fn det(kind: &str, time_s: f64) -> Detection {
        Detection { kind: kind.to_owned(), time_s, kill_s: time_s, confidence: 80 }
    }

    #[test]
    fn detections_match_the_nearest_label_of_their_kind_once() {
        let labels = [
            label(KILL, 10.0, false),
            label(KILL, 12.0, false),
            label(ASSIST, 20.0, false),
            label(KILL, 30.0, false),
            label(KILL, 1.0, true),
        ];
        let detections = [
            det(KILL, 10.4), // label 0
            det(KILL, 10.6), // a second event on banner 0: a false alarm
            det(KILL, 11.7), // label 1, nearer than label 0
            det(KILL, 20.0), // wrong kind for label 2: a false alarm
            det(KILL, 31.6), // beyond the tolerance of label 3: a false alarm
            det(KILL, 1.2),  // the ignored label
        ];
        let m = match_events(&labels, &detections, 1.5);
        assert_eq!(m.hits, [(0, 0), (1, 2)]);
        assert_eq!(m.misses, [2, 3]);
        assert_eq!(m.false_alarms, [1, 3, 4]);
        assert_eq!(m.ignored, [5]);
        assert_eq!(m.watched, [] as [usize; 0]);
    }

    /// A label of a kind its game does not declare (a typo) is refused when the file loads,
    /// naming the kind, and so is a streak, which no report row counts; a file of declared
    /// moments loads.
    #[test]
    fn a_label_of_an_undeclared_kind_or_a_streak_is_refused() {
        let file = |kind: &str| LabelFile {
            clip: "clip.mp4".to_owned(),
            window_s: [0.0, 60.0],
            events: vec![label(KILL, 5.0, false), label(kind, 12.0, false)],
            payloads: Vec::new(),
            numbers: Vec::new(),
        };
        assert_eq!(file(ASSIST).resolve(game("the-finals")), Ok(()));
        for (id, reason) in [
            ("Kill", "is no kind its game declares"),
            ("kil", "is no kind its game declares"),
            ("dance", "is no kind its game declares"),
            ("headshot", "is no kind its game declares"),
            ("multi_kill", "is a streak"),
        ] {
            let refused = file(id).resolve(game("the-finals")).unwrap_err();
            assert!(refused.contains(&format!("12.0 s: `{id}` {reason}")), "{refused}");
        }
    }

    fn game(id: &str) -> &'static [&'static EventDef] {
        bsp_games::by_id(&bsp_model::game::GameId::new(id)).unwrap().events
    }

    /// The label files of the dataset: plain ids, and a headshot kill in the shape written
    /// before the kinds were declared. Both read as Battlefield 6's `headshot`, which is scored
    /// as a kill; THE FINALS, which declares no headshot, refuses the old shape by that id.
    #[test]
    fn a_label_file_of_either_shape_loads_and_is_scored_by_what_its_kinds_count_as() {
        let text = |label: &str| {
            format!(
                r#"{{"clip":"c.mkv","window_s":[0,60],"events":[
                    {{"kind":"kill","time_s":5.0,"source":"owner"}},
                    {label},
                    {{"kind":"assist","time_s":20.0,"source":"owner","note":"n"}}]}}"#
            )
        };
        let old = text(r#"{"kind":"kill","headshot":true,"time_s":12.0,"source":"owner"}"#);
        let plain = text(r#"{"kind":"headshot","time_s":12.0,"source":"owner"}"#);
        for json in [&old, &plain] {
            let mut file: LabelFile = serde_json::from_str(json).unwrap();
            assert_eq!(file.events[1].kind, "headshot");
            file.resolve(game("battlefield-6")).unwrap();
            let kinds: Vec<&str> = file.events.iter().map(|l| l.kind.as_str()).collect();
            assert_eq!(kinds, [KILL, KILL, ASSIST], "a headshot scored as a kill");
        }
        let mut finals: LabelFile = serde_json::from_str(&old).unwrap();
        let refused = finals.resolve(game("the-finals")).unwrap_err();
        assert!(refused.contains("`headshot` is no kind its game declares"), "{refused}");
        let assist = text(r#"{"kind":"assist","headshot":true,"time_s":12.0,"source":"owner"}"#);
        let refused = serde_json::from_str::<LabelFile>(&assist).unwrap_err().to_string();
        assert!(refused.contains("only a kill is"), "{refused}");
        let unknown = text(r#"{"kind":"kill","time_s":12.0,"source":"owner","shot":1}"#);
        assert!(serde_json::from_str::<LabelFile>(&unknown).is_err(), "an unknown field");
    }

    /// A run reports the moments that count as no other kind, in the order the game declares
    /// them; a streak is never a row.
    #[test]
    fn the_report_rows_are_the_moments_that_count_as_no_other_kind() {
        assert_eq!(scored_kinds(game("the-finals")), [KILL, ASSIST, "revive"]);
        assert_eq!(scored_kinds(game("battlefield-6")), [KILL, ASSIST]);
    }

    #[test]
    fn a_watched_banner_is_neither_a_hit_nor_a_miss() {
        let watched = |time_s| Label { watched: true, ..label(ASSIST, time_s, false) };
        let labels = [label(KILL, 10.0, false), watched(50.0), watched(60.0)];
        // The banner at 50 s leaked; the one at 60 s and the kill were dropped.
        let m = match_events(&labels, &[det(ASSIST, 50.2)], 1.5);
        assert_eq!(m.watched, [0], "the leak");
        assert_eq!(m.misses, [0], "the kill; a watched banner without a detection is no miss");
        assert!(m.hits.is_empty() && m.false_alarms.is_empty());
    }
}
