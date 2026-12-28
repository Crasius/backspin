//! A match's highlights as one video: the best kills of its clips one after another.
//!
//! - **Which moments** ([`plan`]): each kill with what the user's [`Cut`] keeps before and after it;
//!   kills close enough that their parts would touch play as one part. The parts with the most
//!   kills go in first until the cut's length is reached, and play in the order they happened.
//! - **Once each.** Clips may overlap: a kill an earlier clip already shows is left out.
//! - **How** ([`make`]): `bsp_media::join` copies the pictures and the sound as they are, into a
//!   new clip of the library made from the first clip it shows. No clip it is made of changes.

use bsp_i18n::t;
use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::{fs, io};

use bsp_media::{Part, join};
use bsp_model::clip::streaks::is_kill;
use bsp_model::clip::{ClipKind, ClipMarker, PartMark, Sidecar};
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, QpcClock, TimeSpan, WallTime, utc_offset_minutes};
use bsp_store::{AppPaths, library};
use serde::{Deserialize, Serialize};

use crate::sessions;

/// A part starts up to a second early, at a whole picture (`bsp_media::join`), so parts closer
/// than this would show the same second twice.
const KEYFRAMES: TimeSpan = TimeSpan::from_secs(1);

/// How a video is cut, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cut {
    /// What a part shows before its first kill.
    pub before: u32,
    /// What it shows after its last one.
    pub after: u32,
    /// The length the parts are chosen for.
    pub longest: u32,
}

impl Default for Cut {
    fn default() -> Self {
        // Our own: a minute is what a short video holds.
        Self { before: 3_000, after: 2_000, longest: 60_000 }
    }
}

/// A clip the video is made of.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub video: PathBuf,
    pub sidecar: Sidecar,
}

/// One part of the video: `start` to `end` of the clip at `source`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub source: usize,
    pub start: TimeSpan,
    pub end: TimeSpan,
    /// When its first and its last kill are.
    pub first: TimeSpan,
    pub last: TimeSpan,
    pub kills: usize,
}

/// Every part of `sources` that shows kills, in the order they happened (module doc).
pub fn moments(sources: &[Source], cut: &Cut) -> Vec<Moment> {
    moments_of(sources, is_kill, cut)
}

/// How many kills `sources` show, each once.
pub fn kills(sources: &[Source]) -> usize {
    moments(sources, &Cut::default()).iter().map(|moment| moment.kills).sum()
}

/// [`moments`] of the markers `counts` picks, which stand in the place of the kills.
pub fn moments_of(
    sources: &[Source],
    counts: fn(&Sidecar, &str) -> bool,
    cut: &Cut,
) -> Vec<Moment> {
    let [before, after] = [cut.before, cut.after].map(|time| TimeSpan::from_millis(time.into()));
    let mut order: Vec<usize> = (0..sources.len()).collect();
    order.sort_by_key(|at| sources.get(*at).map(|source| sessions::span(&source.sidecar)));
    // The time up to which the clips before show the match.
    let mut shown = i64::MIN;
    let mut moments: Vec<Moment> = Vec::new();
    for at in order {
        let Some(Source { sidecar, .. }) = sources.get(at) else { continue };
        let (start, end) = sessions::span(sidecar);
        let kills = sidecar.markers.iter().filter(|m| counts(sidecar, &m.kind));
        let is_new = |at: &TimeSpan| start + at.as_millis() > shown;
        let mut kills: Vec<TimeSpan> = kills.map(|m| m.at).filter(is_new).collect();
        kills.sort();
        shown = shown.max(end);
        let mut last = None;
        for kill in kills {
            let end = (kill + after).min(sidecar.duration);
            let joins = last.is_some_and(|last| kill - last <= before + after + KEYFRAMES);
            last = Some(kill);
            if let Some(moment) = moments.last_mut().filter(|_| joins) {
                (moment.end, moment.last, moment.kills) = (end, kill, moment.kills + 1);
                continue;
            }
            let start = (kill - before).max(TimeSpan::ZERO);
            moments.push(Moment { source: at, start, end, first: kill, last: kill, kills: 1 });
        }
    }
    moments
}

/// The parts of a video of `sources`, cut as `cut` says, in the order they play
/// (module doc).
pub fn plan(sources: &[Source], cut: &Cut) -> Vec<Moment> {
    let moments = moments(sources, cut);
    let longest = TimeSpan::from_millis(cut.longest.into());
    let mut best: Vec<usize> = (0..moments.len()).collect();
    best.sort_by_key(|at| moments.get(*at).map(|moment| Reverse(moment.kills)));
    let mut length = TimeSpan::ZERO;
    best.retain(|at| {
        let Some(moment) = moments.get(*at) else { return false };
        let with = length + (moment.end - moment.start);
        let fits = length == TimeSpan::ZERO || with <= longest;
        if fits {
            length = with;
        }
        fits
    });
    best.sort_unstable();
    best.into_iter().filter_map(|at| moments.get(at).copied()).collect()
}

/// What the library says of the new clip `title` made from the clip `first`: nothing yet of what
/// it shows beyond the game and the tracks.
pub fn made_from(first: &Sidecar, title: String) -> Sidecar {
    Sidecar {
        id: ClipId::new(&QpcClock),
        kind: ClipKind::Export,
        created: QpcClock.wall_now(),
        title: Some(title),
        favourite: false,
        trim: None,
        labels: Vec::new(),
        tags: Vec::new(),
        collections: Vec::new(),
        source_clip: Some(first.id),
        // A new file: the copies of the clip it is made from are of another video.
        copies: Vec::new(),
        brought_back: false,
        moved_from: Vec::new(),
        overlay: None,
        rounds: Vec::new(),
        parts: Vec::new(),
        matches: Vec::new(),
        ..first.clone()
    }
}

/// Where the video of the new clip `sidecar` goes.
pub fn path_of(paths: &AppPaths, sidecar: &Sidecar) -> io::Result<PathBuf> {
    let local = sidecar.created.with_offset_minutes(utc_offset_minutes());
    library::new_clip_path(paths, sidecar, local)
}

/// Adds the written `video` to the library.
pub fn keep(sidecar: &Sidecar, video: &Path) -> io::Result<()> {
    // Without its file the video is no clip of the library: it goes again.
    library::write_new(sidecar, video).map(drop).inspect_err(|_| take_back(video))
}

/// Removes a new video that is no clip.
pub fn take_back(video: &Path) {
    if let Err(error) = fs::remove_file(video)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!("{} stays behind: {error}", video.display());
    }
}

/// Makes the video `title` of `sources` in the library under `paths`; its id and the sentence for
/// the user. `progress` hears the bytes read and their total.
pub fn make(
    paths: &AppPaths,
    (sources, cut): (&[Source], &Cut),
    title: &str,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<(ClipId, String)> {
    let moments = plan(sources, cut);
    let of = |moment: &Moment| sources.get(moment.source);
    let first = moments.first().and_then(of);
    let first = &first.ok_or_else(|| io::Error::other("there is no kill to show"))?.sidecar;
    let mut sidecar = made_from(first, title.to_owned());
    let video = path_of(paths, &sidecar)?;
    let part = |moment: &Moment| {
        Some(Part { file: &of(moment)?.video, start: moment.start, end: moment.end })
    };
    let parts: Vec<Part<'_>> = moments.iter().filter_map(part).collect();
    let report = join(&parts, &video, progress).map_err(io::Error::other)?;
    sidecar.duration = report.summary.duration;
    sidecar.audio.truncate(report.audio_tracks);
    let mut markers = Vec::new();
    for (source, placed) in moments.iter().filter_map(of).zip(&report.parts) {
        sidecar.kinds.extend(source.sidecar.kinds.iter().cloned());
        let played = sessions::span(&source.sidecar).0 + placed.from.as_millis();
        let played = WallTime::from_unix_millis(played);
        sidecar.parts.push(PartMark { at: placed.at, played });
        let held = source.sidecar.markers.iter();
        let held = held.filter(|marker| marker.at >= placed.from && marker.at < placed.to);
        markers.extend(held.map(|marker| {
            let at = marker.at - placed.from + placed.at;
            ClipMarker { at, ..marker.clone() }
        }));
    }
    sidecar.keep_markers(markers);
    keep(&sidecar, &video)?;
    let kills: usize = moments.iter().map(|moment| moment.kills).sum();
    let seconds = sidecar.duration.as_millis() / 1000;
    let length = format!("{}:{:02}", seconds / 60, seconds % 60);
    Ok((sidecar.id, t!("made.highlights", title, kills, length)))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use bsp_media::test_support::{TempDir, frames, write_clip};
    use bsp_model::clip::AudioTrackKind;

    use super::*;
    use crate::sessions::tests::clip;

    fn source(saved: i64, kills: &[i64]) -> Source {
        let kills: Vec<_> = kills.iter().map(|at| ("kill", *at)).collect();
        Source { video: PathBuf::new(), sidecar: clip("cs2", Some("de_nuke"), saved, &kills) }
    }

    fn parts(sources: &[Source]) -> Vec<(usize, i64, i64, usize)> {
        let part = |m: &Moment| (m.source, m.start.as_millis(), m.end.as_millis(), m.kills);
        plan(sources, &Cut::default()).iter().map(part).collect()
    }

    #[test]
    fn kills_play_with_what_led_to_them_and_close_ones_together() {
        // Their parts would touch up to 6 s apart; no part leaves its clip.
        let sources = [source(1_000, &[1, 7, 14, 29])];
        assert_eq!(
            parts(&sources),
            [(0, 0, 9_000, 2), (0, 11_000, 16_000, 1), (0, 26_000, 30_000, 1)]
        );
        assert_eq!(parts(&[source(1_000, &[])]), []);
    }

    #[test]
    fn a_kill_two_clips_show_plays_once_and_in_the_order_it_happened() {
        // The later clip is listed first. It starts 10 s before the end of the earlier one, so
        // its second 5 is the earlier one's second 25.
        let sources = [source(1_020, &[5, 20]), source(1_000, &[25])];
        assert_eq!(parts(&sources), [(1, 22_000, 27_000, 1), (0, 17_000, 22_000, 1)]);
    }

    #[test]
    fn the_parts_with_the_most_kills_fill_a_minute() {
        // Fifteen single kills of 5 s each and one double kill of 6 s, the last one.
        let mut sources: Vec<Source> = (0..15).map(|at| source(1_000 + at * 100, &[10])).collect();
        sources.push(source(9_000, &[10, 11]));
        let parts = parts(&sources);
        assert_eq!(parts.last(), Some(&(15, 7_000, 13_000, 2)));
        assert_eq!(parts.len(), 11, "6 s and ten times 5 s");
        assert_eq!(parts[0].0, 0, "of equal ones the first");
        // A single part longer than that still plays.
        let long = source(1_000, &(0..30).collect::<Vec<_>>());
        assert_eq!(self::parts(&[long]).len(), 1);
    }

    fn library(name: &str) -> (TempDir, AppPaths, Vec<Source>) {
        let dir = TempDir::new(name);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        std::fs::create_dir_all(dir.join("clips").join("cs2")).unwrap();
        // The fixture holds 3 s: a kill in each clip's second second.
        let sources = [1_000, 1_100].map(|saved| {
            let mut sidecar = clip("cs2", Some("de_nuke"), saved, &[("kill", 2), ("death", 2)]);
            sidecar.duration = frames(90);
            sidecar.title = Some("Its own".to_owned());
            sidecar.favourite = true;
            sidecar.tags = vec!["mine".to_owned()];
            let video = dir.join("clips").join("cs2").join(format!("{saved}.mp4"));
            write_clip(&video, &[AudioTrackKind::Game], None);
            library::write_new(&sidecar, &video).unwrap();
            Source { video, sidecar }
        });
        (dir, paths, sources.to_vec())
    }

    #[test]
    fn the_video_is_a_new_clip_of_the_library() {
        let (_dir, paths, sources) = library("montage");
        let bytes = |path: &Path| std::fs::read(path).unwrap();
        let before = bytes(&sources[0].video);
        let mut heard = (0, 0);
        let (id, sentence) = make(
            &paths,
            (&sources, &Cut::default()),
            "Nuke 31/12/22 highlights",
            &mut |done, of| {
                heard = (done, of);
            },
        )
        .unwrap();
        assert!(heard.0 > 0 && heard.0 == heard.1);
        assert_eq!(sentence, "Made Nuke 31/12/22 highlights: 2 kills in 0:06.");
        let scan = library::scan(&paths);
        assert_eq!(scan.entries.len(), 3);
        let made = scan.entries.iter().find(|entry| entry.id == id).unwrap();
        let sidecar = &made.sidecar;
        assert_eq!(
            (sidecar.kind, sidecar.source_clip),
            (ClipKind::Export, Some(sources[0].sidecar.id))
        );
        assert_eq!(sidecar.title.as_deref(), Some("Nuke 31/12/22 highlights"));
        assert_eq!(
            (sidecar.favourite, sidecar.tags.len()),
            (false, 0),
            "the user's own marks stay"
        );
        assert_eq!(sidecar.duration, frames(180));
        let kills: Vec<_> = sidecar.markers.iter().map(|m| (m.kind.as_str(), m.at)).collect();
        let (first, second) = (frames(60), frames(150));
        assert_eq!(kills, [("kill", first), ("death", first), ("kill", second), ("death", second)]);
        assert_eq!(sidecar.facets, sources[0].sidecar.facets);
        // Each part says when it was played: a clip of 3 s ends when it was saved.
        let parts: Vec<_> =
            sidecar.parts.iter().map(|part| (part.at, part.played.as_unix_millis())).collect();
        assert_eq!(parts, [(TimeSpan::ZERO, 997_000), (frames(90), 1_097_000)]);
        assert_eq!(bytes(&sources[0].video), before);
    }

    #[test]
    fn a_video_that_cannot_be_made_leaves_nothing() {
        let (dir, paths, mut sources) = library("montage-broken");
        std::fs::write(&sources[1].video, "no video").unwrap();
        assert!(make(&paths, (&sources, &Cut::default()), "Broken", &mut |_, _| {}).is_err());
        let left = std::fs::read_dir(dir.join("clips").join("cs2")).unwrap().count();
        assert_eq!(left, 4, "two videos and their files");
        sources.clear();
        assert!(make(&paths, (&sources, &Cut::default()), "Empty", &mut |_, _| {}).is_err());
    }

    #[test]
    fn a_video_is_cut_as_the_user_chose() {
        let sources = [source(1_000, &[5, 10, 25])];
        let parts = |cut: Cut| -> Vec<_> {
            let part = |m: &Moment| (m.start.as_millis(), m.end.as_millis());
            plan(&sources, &cut).iter().map(part).collect()
        };
        let short = Cut { before: 1_000, after: 1_000, ..Cut::default() };
        assert_eq!(parts(short), [(4_000, 6_000), (9_000, 11_000), (24_000, 26_000)]);
        // Longer parts touch and play as one.
        let long = Cut { before: 5_000, after: 4_000, ..Cut::default() };
        assert_eq!(parts(long), [(0, 14_000), (20_000, 29_000)]);
        assert_eq!(parts(Cut { longest: 4_000, ..short }).len(), 2);
        assert_eq!(parts(Cut { longest: u32::MAX, ..short }).len(), 3);
        assert_eq!(kills(&sources), 3);
    }
}
