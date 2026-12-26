//! The play of the game: the best run of kills of a match behind a title ([`crate::card`]).
//!
//! - **Which play** ([`pick`]): of the parts a highlights video would show, the one with the best
//!   run; of equal ones the one with more kills, then the shorter.
//! - **The title** lies over the seconds that lead up to the play and never over its first kill:
//!   a kill too close to its clip's start plays without one.
//! - **How** ([`make`]): the recorder's export worker draws the title and encodes the part again,
//!   into a new clip of the library. The clip it is from does not change.

use std::cmp::Reverse;
use std::path::Path;

use bsp_ipc::{Cover, ExportJob, SoundAsk, VideoAsk};
use bsp_model::clip::streaks::is_kill;
use bsp_model::clip::{ClipMarker, PartMark, Trim};
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::AppPaths;

use crate::card::Card;
use crate::montage::{self, Source};
use crate::{export, sessions};

/// How long the title shows (our own, as are the two below).
const TITLE: TimeSpan = TimeSpan::from_secs(3);
/// The clip shows at least this long between the title and the first kill.
const CLEAR: TimeSpan = TimeSpan::from_secs(1);
/// A title that shows shorter than this cannot be read.
const READABLE: TimeSpan = TimeSpan::from_millis(1_500);

/// A run of kills in a clip: when its last one is, and how many they are.
pub type Run = (TimeSpan, usize);

/// The part of a clip that is the play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Play {
    /// Which of the sources it is from.
    pub source: usize,
    pub start: TimeSpan,
    pub end: TimeSpan,
    /// How long the title shows; none when there is no time for it.
    pub title: Option<TimeSpan>,
    /// The kills of its best run.
    pub run: usize,
}

/// The best play of `sources`, whose clips hold the runs `runs` (module doc).
pub fn pick(sources: &[Source], runs: &[Vec<Run>]) -> Option<Play> {
    let plays = montage::moments(sources).into_iter().filter_map(|moment| {
        let sidecar = &sources.get(moment.source)?.sidecar;
        let is_in = |at: TimeSpan| at >= moment.start && at < moment.end;
        let of_clip = runs.get(moment.source).into_iter().flatten();
        let run = of_clip.filter(|(at, _)| is_in(*at)).map(|(_, kills)| *kills).max();
        let kills = sidecar.markers.iter().filter(|marker| is_kill(sidecar, &marker.kind));
        let first = kills.map(|marker| marker.at).filter(|at| is_in(*at)).min()?;
        let start = (moment.start - TITLE).max(TimeSpan::ZERO);
        let title = Some((first - start - CLEAR).min(TITLE)).filter(|shown| *shown >= READABLE);
        // Without a title there is nothing to wait for.
        let start = if title.is_some() { start } else { moment.start };
        let run = run.unwrap_or(1);
        let play = Play { source: moment.source, start, end: moment.end, title, run };
        Some(((run, moment.kills, Reverse(moment.end - moment.start)), play))
    });
    // Of equal ones the first: `max_by_key` alone takes the last.
    let best = plays.reduce(|best, play| if play.0 > best.0 { play } else { best });
    best.map(|(_, play)| play)
}

/// Makes the clip `title` of `play`, a part of `source`, in the library under `paths`; its id and
/// the sentence for the user. `folder` is the add-on's; `progress` hears the frames done and their
/// number.
pub fn make(
    paths: &AppPaths,
    folder: &Path,
    source: &Source,
    (play, title, card): (Play, String, &Card),
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(ClipId, String), String> {
    let mut sidecar = montage::made_from(&source.sidecar, title);
    let video = montage::path_of(paths, &sidecar).map_err(|error| format!("{error}."))?;
    let pixels = folder.join("play.rgba");
    let cover = play.title.and_then(|shown| {
        let drawn = card.pixels(sidecar.video.width, sidecar.video.height)?;
        let kept = std::fs::write(&pixels, drawn);
        kept.inspect_err(|error| tracing::warn!("The title was not written: {error}")).ok()?;
        Some(Cover { pixels: pixels.clone(), shown })
    });
    let job = ExportJob {
        source: source.video.clone(),
        destination: video.clone(),
        range: Some(Trim { start: play.start, end: play.end }),
        video: VideoAsk::AsSource,
        sound: SoundAsk::copy_all(),
        overlay: None,
        cover,
    };
    let made = export::make(&job, folder, "this play", progress);
    export::remove(&pixels);
    sidecar.duration = made.inspect_err(|_| montage::take_back(&video))?;
    let played = sessions::span(&source.sidecar).0 + play.start.as_millis();
    let at = TimeSpan::ZERO;
    sidecar.parts = vec![PartMark { at, played: WallTime::from_unix_millis(played) }];
    let held = source.sidecar.markers.iter();
    let held = held.filter(|marker| marker.at >= play.start && marker.at < play.end);
    let held = held.map(|marker| ClipMarker { at: marker.at - play.start, ..marker.clone() });
    sidecar.keep_markers(held.collect());
    montage::keep(&sidecar, &video).map_err(|error| format!("{error}."))?;
    let name = sidecar.title.as_deref().unwrap_or_default();
    Ok((sidecar.id, format!("Made {name}.")))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::sessions::tests::clip;

    const S: fn(i64) -> TimeSpan = TimeSpan::from_secs;

    fn source(saved: i64, kills: &[i64]) -> Source {
        let kills: Vec<_> = kills.iter().map(|at| ("kill", *at)).collect();
        Source { video: PathBuf::new(), sidecar: clip("cs2", Some("de_nuke"), saved, &kills) }
    }

    #[test]
    fn the_best_run_wins_and_its_title_ends_before_the_first_kill() {
        // Four kills one by one, a double kill, and the same double kill again.
        let sources =
            [source(1_000, &[8, 13, 18, 23]), source(2_000, &[12, 14]), source(3_000, &[12, 14])];
        let double = vec![(S(14), 2)];
        let play = pick(&sources, &[Vec::new(), double.clone(), double]).unwrap();
        let whole = Play { source: 1, start: S(6), end: S(16), title: Some(S(3)), run: 2 };
        assert_eq!(play, whole);
        // No run is told: the part with the most kills.
        assert_eq!(pick(&sources, &[]).unwrap().source, 0);
        assert_eq!(pick(&[source(1_000, &[])], &[]), None);
    }

    #[test]
    fn a_kill_early_in_its_clip_is_never_under_the_title() {
        let of = |kill| {
            let play = pick(&[source(1_000, &[kill])], &[]).unwrap();
            (play.start, play.title)
        };
        assert_eq!(of(6), (S(0), Some(S(3))));
        assert_eq!(of(3), (S(0), Some(S(2))), "shorter");
        assert_eq!(of(2), (S(0), None));
        assert_eq!(of(4), (S(0), Some(S(3))));
    }

    #[test]
    fn a_run_in_another_part_of_the_clip_does_not_count() {
        let sources = [source(1_000, &[5, 25, 26])];
        let play = pick(&sources, &[vec![(S(26), 2)]]).unwrap();
        assert_eq!((play.start, play.run), (S(19), 2));
    }
}
