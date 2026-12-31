//! `report.json` of an evaluation run: per clip the detections, misses, false alarms and the
//! events the dead-state rule dropped, and per scored kind (`crate::labels`: a kind together
//! with the kinds that count as it) the totals with precision and recall
//! (rule `detect`, DT-06), what became of the watched teammates' banners, and how far the time
//! each kill's event carries lies from the kill the review read (`crate::labels`).

use bsp_detect::profile::format::KindScore;
use serde::Serialize;

use crate::labels::{Detection, Label, Matching};
use crate::numbers::Tally;

#[derive(Debug, Serialize)]
pub struct Report {
    pub game: String,
    pub profile_version: u32,
    pub profile_source: String,
    pub warm_up_s: f64,
    pub fps: u32,
    pub tolerance_s: f64,
    pub frames: u64,
    pub totals: Vec<Total>,
    /// How the numbers were read over all clips, for a profile that reads some.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub numbers: Option<Tally>,
    pub clips: Vec<ClipReport>,
    pub sheets: Vec<Sheet>,
}

/// One event kind over all clips. A leaked watched banner counts as a detection without a
/// match, a lost event of the player as a miss.
#[derive(Clone, Debug, Serialize)]
pub struct Total {
    #[serde(flatten)]
    pub score: KindScore,
    pub precision: Option<f64>,
    pub recall: Option<f64>,
    /// Labels of watched teammates' banners.
    pub watched: u32,
    /// Of them, dropped by the dead-state rule, as they should be.
    pub suppressed: u32,
    /// Of them, fired.
    pub leaked: u32,
    /// The player's labelled events the dead-state rule dropped.
    pub lost: u32,
    /// Detections that carry an earlier time than their banner's: a kill marker gave it.
    pub marked: u32,
    /// Hits whose label names the moment of the kill.
    pub timed: u32,
    /// Of them, events within [`ON_TIME_S`] of that moment.
    pub on_time: u32,
    /// The largest distance of an event from its label's moment, in seconds.
    pub worst_s: Option<f64>,
}

/// Our own bound for an event that sits on its kill: half a second.
pub const ON_TIME_S: f64 = 0.5;

#[derive(Debug, Serialize)]
pub struct ClipReport {
    pub clip: String,
    pub window_s: [f64; 2],
    pub frames: u64,
    pub detections: Vec<Detection>,
    pub misses: Vec<Label>,
    pub false_alarms: Vec<Detection>,
    /// Detections matched to labels marked `ignore`: moments the review left undecided.
    pub ignored: Vec<Detection>,
    /// Detections matched to labels marked `watched`: banners the dead-state rule let through.
    pub leaked: Vec<Detection>,
    /// Events the dead-state rule dropped.
    pub suppressed: Vec<Detection>,
    /// How its numbers were read, for a profile that reads some.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub numbers: Option<Tally>,
    #[serde(skip)]
    pub matching: Matching,
    /// The dropped events matched to the labels.
    #[serde(skip)]
    pub suppressed_matching: Matching,
    #[serde(skip)]
    pub labels: Vec<Label>,
}

/// A contact sheet and what each tile shows, left to right, top to bottom.
#[derive(Debug, Serialize)]
pub struct Sheet {
    pub file: String,
    pub tiles: Vec<Tile>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Tile {
    pub clip: String,
    pub time_s: f64,
    pub kind: String,
    pub what: &'static str,
}

/// Totals over all clips per kind of `kinds`, the scored kinds of the game
/// (`crate::labels::scored_kinds`), in their order.
pub fn totals(clips: &[ClipReport], kinds: &[&str]) -> Vec<Total> {
    kinds
        .iter()
        .map(|&kind| {
            let mut score =
                KindScore { kind: kind.to_owned(), labelled: 0, detected: 0, matched: 0 };
            let (mut watched, mut suppressed, mut leaked, mut lost) = (0, 0, 0, 0);
            let mut marked = 0;
            let mut errors: Vec<f64> = Vec::new();
            for clip in clips {
                let ignored = |d: usize| clip.matching.ignored.contains(&d);
                let of_kind = |ids: &[usize], events: &[Detection]| {
                    count(ids.iter().filter(|&&d| events.get(d).is_some_and(|x| x.kind == kind)))
                };
                let player = |l: &&Label| l.kind == kind && !l.ignore && !l.watched;
                score.labelled += count(clip.labels.iter().filter(player));
                score.detected += count(
                    clip.detections
                        .iter()
                        .enumerate()
                        .filter(|(d, x)| x.kind == kind && !ignored(*d)),
                );
                let hits: Vec<usize> = clip.matching.hits.iter().map(|&(_, d)| d).collect();
                score.matched += of_kind(&hits, &clip.detections);
                watched += count(clip.labels.iter().filter(|l| l.kind == kind && l.watched));
                leaked += of_kind(&clip.matching.watched, &clip.detections);
                suppressed += of_kind(&clip.suppressed_matching.watched, &clip.suppressed);
                let dropped: Vec<usize> =
                    clip.suppressed_matching.hits.iter().map(|&(_, d)| d).collect();
                lost += of_kind(&dropped, &clip.suppressed);
                let of_kind = clip.detections.iter().filter(|x| x.kind == kind);
                marked += count(of_kind.filter(|x| x.kill_s < x.time_s));
                errors.extend(clip.matching.hits.iter().filter_map(|&(l, d)| {
                    let (label, found) = (clip.labels.get(l)?, clip.detections.get(d)?);
                    (found.kind == kind).then_some((found.kill_s - label.kill_s?).abs())
                }));
            }
            let ratio = |num: u32, den: u32| (den > 0).then(|| f64::from(num) / f64::from(den));
            Total {
                precision: ratio(score.matched, score.detected),
                recall: ratio(score.matched, score.labelled),
                score,
                watched,
                suppressed,
                leaked,
                lost,
                marked,
                timed: count(errors.iter()),
                on_time: count(errors.iter().filter(|&&error| error <= ON_TIME_S)),
                worst_s: errors.iter().copied().max_by(f64::total_cmp),
            }
        })
        .collect()
}

fn count<T>(items: impl Iterator<Item = T>) -> u32 {
    u32::try_from(items.count()).unwrap_or(u32::MAX)
}
