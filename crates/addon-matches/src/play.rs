//! The play of the game: the best run of kills of a match behind a title ([`crate::card`]).
//!
//! - **Which play** ([`pick`]): of the parts a highlights video would show, the one with the best
//!   run; of equal ones the one with more kills, then the shorter. A match without a run of two
//!   has the part with the most kills and assists, of equal ones the one with more kills. Damage
//!   cannot choose: the client tells the match's, not when it was dealt; the title shows it.
//! - **The title** lies over the seconds that lead up to the play and never over its first kill:
//!   one too close to its clip's start plays without one.
//! - **How** ([`make`]): the recorder's export worker draws the title and encodes the part again,
//!   into a new clip of the library. The clip it is from does not change.

use std::cmp::Reverse;
use std::path::Path;

use bsp_ipc::{Cover, ExportJob, SoundAsk, VideoAsk};
use bsp_model::clip::streaks::is_kill;
use bsp_model::clip::{ClipMarker, PartMark, Sidecar, Trim};
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::AppPaths;

use crate::card::Card;
use crate::montage::{self, Moment, Source};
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
    /// The kills of its best run; none in a play of assists.
    pub run: usize,
}

impl Play {
    /// The kills and the assists it shows of its clip `sidecar`.
    pub fn shown(&self, sidecar: &Sidecar) -> (usize, usize) {
        let here = |marker: &&ClipMarker| marker.at >= self.start && marker.at < self.end;
        let here = || sidecar.markers.iter().filter(here);
        let kills = here().filter(|marker| is_kill(sidecar, &marker.kind)).count();
        (kills, here().filter(|marker| sessions::is_part(sidecar, &marker.kind)).count() - kills)
    }
}

/// The best play of `sources`, whose clips hold the runs `runs` (module doc).
pub fn pick(sources: &[Source], runs: &[Vec<Run>]) -> Option<Play> {
    let of_run = best(sources, runs, is_kill).filter(|play| play.run > 1);
    of_run.or_else(|| best(sources, runs, sessions::is_part))
}

/// When the first kill of the run that ends with `last` is, as far back as the clip tells it.
fn begin(of_clip: &[Run], last: Run) -> TimeSpan {
    let mut first = last;
    while let Some(before) =
        of_clip.iter().filter(|(at, _)| *at < first.0).max_by_key(|(at, _)| *at)
        && before.1 + 1 == first.1
    {
        first = *before;
    }
    first.0
}

/// The best of the parts that show markers `counts` picks.
fn best(sources: &[Source], runs: &[Vec<Run>], counts: fn(&Sidecar, &str) -> bool) -> Option<Play> {
    let plays = montage::moments_of(sources, counts).into_iter().filter_map(|moment| {
        let sidecar = &sources.get(moment.source)?.sidecar;
        let is_in = |at: TimeSpan| at >= moment.start && at < moment.end;
        let of_clip = runs.get(moment.source).map_or(&[][..], Vec::as_slice);
        let run = of_clip.iter().filter(|(at, _)| is_in(*at)).max_by_key(|(_, kills)| *kills);
        // The game leaves a run more time between two kills than a part holds.
        let begins = run.map(|run| begin(of_clip, *run) - montage::BEFORE);
        let begins = begins.map_or(moment.start, |at| at.max(TimeSpan::ZERO).min(moment.start));
        let moment = Moment { start: begins, ..moment };
        let is_in = |at: TimeSpan| at >= moment.start && at < moment.end;
        let marks = sidecar.markers.iter().filter(|marker| counts(sidecar, &marker.kind));
        let first = marks.map(|marker| marker.at).filter(|at| is_in(*at)).min()?;
        let start = (moment.start - TITLE).max(TimeSpan::ZERO);
        let title = Some((first - start - CLEAR).min(TITLE)).filter(|shown| *shown >= READABLE);
        // Without a title there is nothing to wait for.
        let start = if title.is_some() { start } else { moment.start };
        let mut play = Play { source: moment.source, start, end: moment.end, title, run: 0 };
        let shown = play.shown(sidecar);
        play.run = run.map_or(0, |(_, kills)| *kills).max(shown.0.min(1));
        let length = Reverse(moment.end - moment.start);
        let (kills, assists) = shown;
        let parts = if play.run > 1 { kills } else { kills + assists };
        Some(((play.run.max(1), parts, kills, length), play))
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
    let why = card.run.to_lowercase();
    let why = if why.is_empty() { String::new() } else { format!(", chosen for: {why}") };
    Ok((sidecar.id, format!("Made {name}{why}.")))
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
    fn a_run_plays_from_its_first_kill_however_far_apart_they_are() {
        // The game leaves ten seconds between two kills of a run; the kill at 4 s is of no run.
        let sources = [source(1_000, &[4, 12, 14, 23])];
        let runs = [vec![(S(4), 1), (S(12), 1), (S(14), 2), (S(23), 3)]];
        let play = pick(&sources, &runs).unwrap();
        let whole = Play { source: 0, start: S(6), end: S(25), title: Some(S(3)), run: 3 };
        assert_eq!(play, whole);
        assert_eq!(play.shown(&sources[0].sidecar), (3, 0));
    }

    #[test]
    fn without_a_run_the_most_kills_and_assists_win() {
        let of = |saved, marks: &[(&str, i64)]| Source {
            video: PathBuf::new(),
            sidecar: clip("cs2", Some("de_nuke"), saved, marks),
        };
        let fight = of(2_000, &[("assist", 9), ("kill", 11), ("assist", 13)]);
        let sources = [of(1_000, &[("kill", 10)]), fight.clone()];
        let play = pick(&sources, &[]).unwrap();
        let whole = Play { source: 1, start: S(3), end: S(15), title: Some(S(3)), run: 1 };
        assert_eq!(play, whole);
        assert_eq!(play.shown(&sources[1].sidecar), (1, 2));
        // A double kill is more than a fight with as many people in it.
        let double = of(3_000, &[("kill", 10), ("kill", 12)]);
        let runs = [Vec::new(), vec![(S(12), 2)]];
        assert_eq!(pick(&[fight, double], &runs).unwrap().source, 1);
        // A match of assists alone has its play too.
        assert_eq!(pick(&[of(1_000, &[("assist", 10)])], &[]).unwrap().run, 0);
    }

    #[test]
    fn a_run_in_another_part_of_the_clip_does_not_count() {
        let sources = [source(1_000, &[5, 25, 26])];
        let play = pick(&sources, &[vec![(S(26), 2)]]).unwrap();
        assert_eq!((play.start, play.run), (S(19), 2));
    }
}
