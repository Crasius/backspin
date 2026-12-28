//! The play of the game: the best run of kills of a match behind a title ([`crate::card`]).
//!
//! - **Which play** ([`pick`]): of the parts a highlights video would show, the one with the best
//!   run; of equal ones the one with more kills, then the shorter. A match without a run of two
//!   has the part with the most kills and assists, of equal ones the one with more kills. Damage
//!   cannot choose: the client tells the match's, not when it was dealt; the title shows it.
//! - **The title** stands alone before the clip starts, then fades off its first moments: nothing
//!   of the play runs unseen. The play ends [`TAIL`] later than a highlight and fades out.
//! - **How** ([`make`]): the recorder's export worker draws the title and encodes the part again,
//!   into a new clip of the library. The clip it is from does not change.
//! - **Its picture** in the library is the title ([`keep_picture`]), so the card stands out among
//!   the match's other clips.

use bsp_i18n::{inside, t};
use std::cmp::Reverse;
use std::io;
use std::path::Path;

use bsp_ipc::{Cover, ExportJob, SoundAsk, VideoAsk};
use bsp_model::clip::streaks::is_kill;
use bsp_model::clip::{ClipMarker, PartMark, Sidecar, Trim};
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::Bitrate;
use bsp_store::AppPaths;
use bsp_store::library::picture::{self, PICTURE_WIDTH, Stamp};

use crate::card::Card;
use crate::montage::{self, Moment, Source};
use crate::{export, sessions};

/// How long the title stands alone (our own, as are the three below).
const TITLE: TimeSpan = TimeSpan::from_millis(2_500);
/// How long it fades off the clip, which starts this much earlier for it.
const FADE: TimeSpan = TimeSpan::from_millis(700);
/// What the play shows more after its last kill than a highlight does.
const TAIL: TimeSpan = TimeSpan::from_secs(2);
/// How long picture and sound fade at the end, and at most a third of what follows the last kill.
const ENDING: TimeSpan = TimeSpan::from_millis(1_200);
/// The mixed sound's bitrate, the recorder's own for a track.
const SOUND: Bitrate = Bitrate::from_kbps(192);

/// A run of kills in a clip: when its last one is, and how many they are.
pub type Run = (TimeSpan, usize);

/// The part of a clip that is the play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Play {
    /// Which of the sources it is from.
    pub source: usize,
    pub start: TimeSpan,
    pub end: TimeSpan,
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

    /// How long it fades out: a clip can end soon after the last kill, which has to be seen.
    fn ending(&self, sidecar: &Sidecar) -> TimeSpan {
        let marks = sidecar.markers.iter().filter(|m| sessions::is_part(sidecar, &m.kind));
        let last = marks.map(|marker| marker.at).filter(|at| *at < self.end).max();
        let after = self.end - last.unwrap_or(self.start);
        ENDING.min(TimeSpan::from_millis(after.as_millis() / 3))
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
        let start = (moment.start - FADE).max(TimeSpan::ZERO);
        let end = (moment.end + TAIL).min(sidecar.duration.max(moment.end));
        let mut play = Play { source: moment.source, start, end, run: 0 };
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
    let drawn = card.pixels(sidecar.video.width, sidecar.video.height);
    let cover = drawn.and_then(|drawn| {
        let kept = std::fs::write(&pixels, drawn);
        kept.inspect_err(|error| tracing::warn!("The title was not written: {error}")).ok()?;
        let ending = play.ending(&source.sidecar);
        Some(Cover { pixels: pixels.clone(), shown: TITLE, fade: FADE, ending })
    });
    // Where the clip starts in the new file.
    let waits = cover.as_ref().map_or(TimeSpan::ZERO, |cover| cover.shown);
    let is_titled = cover.is_some();
    let job = ExportJob {
        source: source.video.clone(),
        destination: video.clone(),
        range: Some(Trim { start: play.start, end: play.end }),
        video: VideoAsk::AsSource,
        // One track, which can fade; a copied one starts and ends at once.
        sound: SoundAsk::Mix { bitrate: SOUND, gains: Vec::new() },
        overlay: None,
        cover,
    };
    let made = export::make(&job, folder, "play", progress);
    export::remove(&pixels);
    sidecar.duration = made.inspect_err(|_| montage::take_back(&video))?;
    sidecar.audio.truncate(1);
    let played = sessions::span(&source.sidecar).0 + (play.start - waits).as_millis();
    let at = TimeSpan::ZERO;
    sidecar.parts = vec![PartMark { at, played: WallTime::from_unix_millis(played) }];
    let held = source.sidecar.markers.iter();
    let held = held.filter(|marker| marker.at >= play.start && marker.at < play.end);
    let held =
        held.map(|marker| ClipMarker { at: marker.at - play.start + waits, ..marker.clone() });
    sidecar.keep_markers(held.collect());
    if is_titled {
        // Before the clip is in the library, which makes a picture where it finds none.
        keep_picture(card, &sidecar, &video)
            .unwrap_or_else(|error| tracing::warn!("The title is not the clip's picture: {error}"));
    }
    montage::keep(&sidecar, &video).map_err(|error| format!("{error}."))?;
    let name = sidecar.title.as_deref().unwrap_or_default();
    let said = match card.run.as_str() {
        "" => t!("made.play", title = name),
        why => t!("made.play_for", title = name, why = inside(why)),
    };
    Ok((sidecar.id, said))
}

/// Stores the title as the picture of the clip `sidecar`, whose video is `video`.
fn keep_picture(card: &Card, sidecar: &Sidecar, video: &Path) -> io::Result<()> {
    let of = sidecar.video;
    let width = of.width.min(PICTURE_WIDTH);
    let height = (of.height * width / of.width.max(1)).max(1);
    let drawn = card.pixels(width, height).ok_or_else(|| io::Error::other("it was not drawn"))?;
    let video_bytes = std::fs::metadata(video)?.len();
    let stamp = Stamp { moment: picture::moment(sidecar), video_bytes };
    picture::write_picture(video, &picture::encode(width, height, &drawn, stamp)?).map(drop)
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
    fn the_best_run_wins() {
        // Four kills one by one, a double kill, and the same double kill again.
        let sources =
            [source(1_000, &[8, 13, 18, 23]), source(2_000, &[12, 14]), source(3_000, &[12, 14])];
        let double = vec![(S(14), 2)];
        let play = pick(&sources, &[Vec::new(), double.clone(), double]).unwrap();
        let whole = Play { source: 1, start: S(9) - FADE, end: S(18), run: 2 };
        assert_eq!(play, whole);
        // No run is told: the part with the most kills.
        assert_eq!(pick(&sources, &[]).unwrap().source, 0);
        assert_eq!(pick(&[source(1_000, &[])], &[]), None);
    }

    #[test]
    fn a_play_at_its_clips_edges_stays_in_the_clip() {
        let mut early = source(1_000, &[2]);
        early.sidecar.duration = S(5);
        let play = pick(&[early], &[]).unwrap();
        assert_eq!((play.start, play.end), (S(0), S(5)));
        let ending = |ends| Play { end: S(ends), ..play }.ending(&source(1_000, &[2]).sidecar);
        assert_eq!((ending(3), ending(8)), (TimeSpan::from_millis(333), ENDING));
    }

    #[test]
    fn a_run_plays_from_its_first_kill_however_far_apart_they_are() {
        // The game leaves ten seconds between two kills of a run; the kill at 4 s is of no run.
        let sources = [source(1_000, &[4, 12, 14, 23])];
        let runs = [vec![(S(4), 1), (S(12), 1), (S(14), 2), (S(23), 3)]];
        let play = pick(&sources, &runs).unwrap();
        let whole = Play { source: 0, start: S(9) - FADE, end: S(27), run: 3 };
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
        let whole = Play { source: 1, start: S(6) - FADE, end: S(17), run: 1 };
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
    fn the_library_takes_the_title_as_the_clips_picture() {
        let dir = bsp_media::test_support::TempDir::new("play-picture");
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        let mut sidecar = source(1_000, &[5]).sidecar;
        (sidecar.video.width, sidecar.video.height) = (2560, 1440);
        let video = montage::path_of(&paths, &sidecar).unwrap();
        std::fs::create_dir_all(video.parent().unwrap()).unwrap();
        std::fs::write(&video, b"video").unwrap();
        let card = Card { run: "Quadra kill".to_owned(), ..Card::default() };
        keep_picture(&card, &sidecar, &video).unwrap();
        montage::keep(&sidecar, &video).unwrap();
        // The stamp the library asks for: it makes no other picture.
        let scan = bsp_store::library::scan(&paths);
        let entry = &scan.entries[0];
        let jpeg = picture::read_stored(&entry.video_path, Stamp::of(entry)).unwrap();
        let shown = picture::decode(&jpeg, PICTURE_WIDTH).unwrap();
        assert_eq!((shown.width, shown.height), (816, 459));
        let light = shown.pixels.as_chunks::<4>().0.iter().filter(|pixel| pixel[1] > 200).count();
        assert!(light > 2_000, "the title's words: {light}");
    }

    #[test]
    fn a_run_in_another_part_of_the_clip_does_not_count() {
        let sources = [source(1_000, &[5, 25, 26])];
        let play = pick(&sources, &[vec![(S(26), 2)]]).unwrap();
        assert_eq!((play.start, play.run), (S(22) - FADE, 2));
    }
}
