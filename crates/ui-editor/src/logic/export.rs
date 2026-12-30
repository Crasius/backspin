//! What the editor's saves write, decided before anything touches the disk: Trim's two lossless
//! saves and "Export with overlay".
//!
//! **Save as new clip** ([`ExportPlan`]): the frames to keep, the audio tracks to keep, the new
//! clip's file name next to the source and its sidecar, and the label the source earns (DT-10).
//!
//! - **The new sidecar** is the source's, re-made: a new id, kind [`ClipKind::Export`],
//!   `source_clip` set, created now, the markers inside the kept range moved to their offset from
//!   its first frame with the course of a recording's part (`bsp_model::clip::course`), only the
//!   kept audio tracks, no trim, no favourite, no labels. Its duration is
//!   the kept range's and it began when the source did until the trim reports what it wrote
//!   ([`written`]).
//! - **The kinds** of the markers it keeps come with them ([`Sidecar::keep_markers`]): the new clip
//!   describes its own markers in the source's words, and a kind none of its markers use stays
//!   behind. A new file is written in this build's version, whatever the source's.
//! - **The name** is `<game> <date time> <what happens>.mp4` (the events of the kept range, else
//!   `Edit`; [`bsp_model::clip::clip_file_stem`]) in local time beside the source, with ` (2)` to `
//!   (99)` when the name is taken by a video or a sidecar (rule `desktop`, Clip library). The
//!   source's title stays in the sidecar but not in the name: it names the whole source, the user's
//!   rename or a source's moment, which the kept range may leave out.
//!
//! **A part of a long recording** ([`ExportPlan::part`]): the same, but kind [`ClipKind::Auto`], no
//! title, every sound track, named as an auto clip by its events and its moment, and filed under
//! the facets of the match its start lies in.
//!
//! **Trim this clip** ([`CutPlan`]): the same frames and tracks, written over the clip's own
//! video. The sidecar stays the clip's: its id, kind, title, tags, favourite and time; the
//! markers inside the kept range move to their offset from its first frame and the others go
//! (their kinds as in a new clip's sidecar), only the kept audio tracks stay, the duration and when
//! it began are the written file's, and a trim an older version kept in the sidecar goes.
//!
//! **Export with overlay** ([`OverlayExportPlan`]; `crate::overlay_export`): the whole clip
//! written again with the overlay's parts burnt into its picture. The new sidecar is the
//! source's, re-made as a trimmed copy's is: a new id, kind [`ClipKind::Export`], `source_clip`
//! set, created now, no favourite, no labels, no cloud copies. Its own `overlay` is the one burnt in,
//! switched off: a clip without one follows its game's, which would be drawn over the picture that
//! has it already. It has no films either. Its name is an edit's.
//!
//! Both lossless saves:
//! - **Films** ([`bsp_model::clip::overlay::films`]) stay with the pictures they lie over: they move by what the
//!   trim reports ([`written`]), which may begin before the in point's frame.
//! - **Audio**: a lossless trim copies samples and cannot change a track's volume, so the volume
//!   the user set is for listening; a track whose keep switch is off is left out.
//! - **Labels** are recorded only when the user opted in ([`Labels`]) and only on auto clips:
//!   either save marks the source [`Label::Kept`], deleting it [`Label::Deleted`].
//!
//! **The Export list** ([`presets`]): the stage's entries for the export presets, whose exports the
//! app's queue writes, not these plans.

pub mod presets;

use std::path::{Path, PathBuf};

use bsp_media::TrimReport;
use bsp_model::clip::{
    AudioTrackInfo, ClipKind, ClipMarker, Films, InputOverlay, Label, SIDECAR_VERSION, Sidecar,
    clip_file_stem,
};
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};

use super::frames::Grid;
use super::trim::TrimRange;

/// Whether the editor records the user's verdicts on auto clips (DT-10, opt-in).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Labels {
    Record,
    Off,
}

impl Labels {
    /// `Record` when the user opted in (`AutoClipSettings::verdict_labels`).
    pub fn opted_in(on: bool) -> Self {
        if on { Self::Record } else { Self::Off }
    }
}

/// The new clip's identity: its id and when it is made, in UTC and in local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    pub id: ClipId,
    pub created: WallTime,
    pub local: WallTime,
}

/// Everything a trimmed save writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportPlan {
    /// The in frame's presentation time.
    pub in_at: TimeSpan,
    /// The out frame's presentation time, inclusive.
    pub out_at: TimeSpan,
    /// One flag per audio track of the source file, in file order.
    pub keep_audio: Vec<bool>,
    /// The folder the new clip goes to: the source's.
    pub dir: PathBuf,
    /// The file stem before any ` (n)` suffix.
    pub stem: String,
    pub sidecar: Sidecar,
    /// The label the source's sidecar gains, if any.
    pub source_label: Option<Label>,
}

impl ExportPlan {
    /// The plan for keeping `range` of `source` (its sidecar and video path), with
    /// `keep_audio[i]` for the source file's audio track `i`.
    pub fn new(
        (source, video_path): (&Sidecar, &Path),
        (range, grid): (TrimRange, &Grid),
        keep_audio: Vec<bool>,
        made: Made,
        labels: Labels,
    ) -> Self {
        let kept_end = range.kept_end(grid);
        let markers = shifted_markers(&source.markers, range.start(), kept_end);
        let audio = kept_tracks(&source.audio, &keep_audio);
        let mut sidecar = Sidecar {
            version: source.version.max(SIDECAR_VERSION),
            id: made.id,
            kind: ClipKind::Export,
            created: made.created,
            duration: range.kept(grid),
            audio,
            favourite: false,
            trim: None,
            labels: Vec::new(),
            source_clip: Some(source.id),
            // A new file: the source's copies in the cloud are of another video.
            copies: Vec::new(),
            brought_back: false,
            moved_from: Vec::new(),
            interrupted: None,
            input_removed: false,
            ..source.clone()
        };
        sidecar.keep_markers(markers);
        sidecar.keep_course(range.start(), kept_end);
        Self {
            in_at: range.start(),
            out_at: range.end(),
            keep_audio,
            dir: video_path.parent().map(Path::to_path_buf).unwrap_or_default(),
            // Named by the kept range's events, never the source's title (module doc).
            stem: clip_file_stem(
                &source.game_name,
                made.local,
                ClipKind::Export,
                None,
                (sidecar.markers.as_slice(), sidecar.kinds.as_slice()),
            ),
            sidecar,
            source_label: verdict(source, Label::Kept, labels),
        }
    }

    /// The plan for one clip of a long recording's split: the part `start` to `end` of `source`
    /// (its sidecar and video path) as an auto clip made at `made`, named by its events; the
    /// recording's title stays with the recording. Every sound track is kept: the save fills
    /// `keep_audio` from the file (`ClipFiles::save_parts`).
    pub fn part(
        (source, video_path): (&Sidecar, &Path),
        (start, end): (TimeSpan, TimeSpan),
        made: Made,
    ) -> Self {
        let markers = shifted_markers(&source.markers, start, end);
        let mut sidecar = Sidecar {
            version: source.version.max(SIDECAR_VERSION),
            id: made.id,
            kind: ClipKind::Auto,
            created: made.created,
            duration: end - start,
            title: None,
            favourite: false,
            trim: None,
            labels: Vec::new(),
            source_clip: Some(source.id),
            // A new file: the recording's copies in the cloud are of another video.
            copies: Vec::new(),
            brought_back: false,
            moved_from: Vec::new(),
            interrupted: None,
            input_removed: false,
            ..source.clone()
        };
        sidecar.keep_markers(markers);
        sidecar.keep_course(start, end);
        // Filed under its own match, not the recording's last one.
        if let Some(standing) = sidecar.matches.first() {
            sidecar.facets.clone_from(&standing.facets);
        }
        Self {
            in_at: start,
            // The out frame is the one the part's last instant shows.
            out_at: (end - TimeSpan::from_hns(1)).max(start),
            keep_audio: Vec::new(),
            dir: video_path.parent().map(Path::to_path_buf).unwrap_or_default(),
            stem: clip_file_stem(
                &source.game_name,
                made.local,
                ClipKind::Auto,
                None,
                (sidecar.markers.as_slice(), sidecar.kinds.as_slice()),
            ),
            sidecar,
            source_label: None,
        }
    }
}

/// Everything an export with the overlay writes.
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayExportPlan {
    /// The folder the new clip goes to: the source's.
    pub dir: PathBuf,
    /// The file stem before any ` (n)` suffix.
    pub stem: String,
    /// The new clip's sidecar; its duration is the source's until the export reports its own.
    pub sidecar: Sidecar,
    /// What is burnt in: what the clip shows now.
    pub overlay: InputOverlay,
}

impl OverlayExportPlan {
    /// The plan for exporting the clip of `source` (its sidecar and video path) with `overlay`.
    pub fn new((source, video_path): (&Sidecar, &Path), overlay: InputOverlay, made: Made) -> Self {
        let sidecar = Sidecar {
            version: source.version.max(SIDECAR_VERSION),
            id: made.id,
            kind: ClipKind::Export,
            created: made.created,
            favourite: false,
            trim: None,
            labels: Vec::new(),
            source_clip: Some(source.id),
            // A new file: the source's copies in the cloud are of another video.
            copies: Vec::new(),
            brought_back: false,
            moved_from: Vec::new(),
            interrupted: None,
            input_removed: false,
            // Burnt in (module doc).
            overlay: Some(InputOverlay { on: false, films: Films::default(), ..overlay.clone() }),
            ..source.clone()
        };
        Self {
            dir: video_path.parent().map(Path::to_path_buf).unwrap_or_default(),
            stem: clip_file_stem(
                &source.game_name,
                made.local,
                ClipKind::Export,
                None,
                (sidecar.markers.as_slice(), sidecar.kinds.as_slice()),
            ),
            sidecar,
            overlay,
        }
    }
}

/// Gives `own` what others than the stage write into the clip `now` describes: its tags, its
/// collections and what add-ons keep in it.
pub fn take_others(own: &mut Sidecar, now: &Sidecar) {
    if own.tags != now.tags {
        own.tags.clone_from(&now.tags);
    }
    if own.collections != now.collections {
        own.collections.clone_from(&now.collections);
    }
    if own.ext != now.ext {
        own.ext.clone_from(&now.ext);
    }
}

/// What "Trim this clip" writes over the clip's own video (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutPlan {
    /// The in frame's presentation time.
    pub in_at: TimeSpan,
    /// The out frame's presentation time, inclusive.
    pub out_at: TimeSpan,
    /// The end of the out frame: markers from here on are dropped.
    pub kept_end: TimeSpan,
    /// One flag per audio track of the clip's file, in file order.
    pub keep_audio: Vec<bool>,
    /// The label the clip gains, if any.
    pub label: Option<Label>,
}

impl CutPlan {
    /// The plan for cutting the clip of `sidecar` down to `range`, with `keep_audio[i]` for its
    /// file's audio track `i`.
    pub fn new(
        sidecar: &Sidecar,
        (range, grid): (TrimRange, &Grid),
        keep_audio: Vec<bool>,
        labels: Labels,
    ) -> Self {
        Self {
            in_at: range.start(),
            out_at: range.end(),
            kept_end: range.kept_end(grid),
            keep_audio,
            label: verdict(sidecar, Label::Kept, labels),
        }
    }

    /// Makes `sidecar` the one of the cut clip, whose video is the one of `report` (module doc).
    pub fn apply(&self, sidecar: &mut Sidecar, report: &TrimReport) {
        sidecar.keep_markers(shifted_markers(&sidecar.markers, self.in_at, self.kept_end));
        sidecar.keep_course(self.in_at, self.kept_end);
        sidecar.audio = kept_tracks(&sidecar.audio, &self.keep_audio);
        written(sidecar, report);
        sidecar.trim = None;
        sidecar.labels.extend(self.label.clone());
    }
}

/// Says in `sidecar` what the trim of `report` really cut and wrote.
pub fn written(sidecar: &mut Sidecar, report: &TrimReport) {
    sidecar.cut_to(report.from, report.duration);
}

/// The tracks of `audio` whose flag in `keep` is on; a track without a flag stays.
fn kept_tracks(audio: &[AudioTrackInfo], keep: &[bool]) -> Vec<AudioTrackInfo> {
    audio
        .iter()
        .zip(keep.iter().chain(std::iter::repeat(&true)))
        .filter(|(_, keep)| **keep)
        .map(|(track, _)| *track)
        .collect()
}

/// The markers inside `[start, end)`, moved to their offset from `start`.
pub fn shifted_markers(markers: &[ClipMarker], start: TimeSpan, end: TimeSpan) -> Vec<ClipMarker> {
    markers
        .iter()
        .filter(|marker| marker.at >= start && marker.at < end)
        .map(|marker| ClipMarker { at: marker.at - start, ..marker.clone() })
        .collect()
}

/// The label `verdict` for the clip of `sidecar`, when labels are recorded, the clip is an auto
/// clip and it does not carry the label yet.
pub fn verdict(sidecar: &Sidecar, verdict: Label, labels: Labels) -> Option<Label> {
    let wanted = labels == Labels::Record
        && sidecar.kind == ClipKind::Auto
        && !sidecar.labels.contains(&verdict);
    wanted.then_some(verdict)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;

    use bsp_media::test_support::TempDir;
    use bsp_model::clip::kinds;
    use bsp_model::clip::overlay::Place;
    use bsp_model::clip::overlay::films::{Entry, Film, FilmId, Source};
    use bsp_model::clip::{AudioTrackKind, Trim, VideoCodec, VideoInfo};
    use bsp_model::event::{Confidence, EventSource, Mark};
    use bsp_model::game::GameId;
    use bsp_model::settings::OverlaySettings;
    use bsp_model::units::{Bitrate, ByteSize, FrameRate};
    use bsp_store::AppPaths;
    use bsp_store::library;
    use bsp_store::library::catalogue::Catalogue;

    use super::*;

    /// A marker of the kind `kind` at `millis`.
    pub(crate) fn marker(kind: &str, millis: i64) -> ClipMarker {
        ClipMarker {
            kind: kind.to_owned(),
            value: 0,
            lead: TimeSpan::ZERO,
            at: TimeSpan::from_millis(millis),
            source: EventSource::GameApi,
            confidence: Confidence::CERTAIN,
            label: None,
        }
    }

    fn track(kind: AudioTrackKind) -> AudioTrackInfo {
        AudioTrackInfo { kind, sample_rate: 48_000, channels: 2 }
    }

    /// When the first picture of [`source`] was taken.
    pub(crate) const BEGAN: WallTime = WallTime::from_unix_millis(1_793_999_955_000);

    /// The report of a trim that took `from` off the start and wrote `duration`.
    fn report(from: TimeSpan, duration: TimeSpan) -> TrimReport {
        TrimReport {
            exact_start: true,
            from,
            hidden_lead_in: TimeSpan::ZERO,
            duration,
            frames: 1,
            video_samples: 1,
            audio_samples: Vec::new(),
            bytes: ByteSize::from_bytes(1),
        }
    }

    /// A clip of an older version as it reads: its kinds are those its markers name.
    pub(crate) fn source(kind: ClipKind) -> Sidecar {
        let mut source = Sidecar {
            overlay: None,
            version: 1,
            id: ClipId::from_u128(7),
            game: GameId::new("cs2"),
            game_name: "Counter-Strike 2".to_owned(),
            kind,
            created: WallTime::from_unix_millis(1_794_000_000_000),
            began: Some(BEGAN),
            duration: TimeSpan::from_secs(45),
            video: VideoInfo {
                codec: VideoCodec::Av1,
                width: 2560,
                height: 1440,
                frame_rate: FrameRate::fps(30),
                bitrate: Bitrate::from_mbps(100),
                hdr: false,
            },
            audio: vec![track(AudioTrackKind::Game), track(AudioTrackKind::Microphone)],
            markers: Vec::new(),
            kinds: Vec::new(),
            title: Some("Mirage".to_owned()),
            favourite: true,
            trim: None,
            labels: Vec::new(),
            source_clip: None,
            facets: Vec::new(),
            copies: Vec::new(),
            brought_back: false,
            moved_from: Vec::new(),
            interrupted: None,
            input_removed: false,
            ext: std::collections::BTreeMap::new(),
            collections: Vec::new(),
            rounds: Vec::new(),
            matches: Vec::new(),
            tags: Vec::new(),
        };
        source.keep_markers(vec![
            marker("kill", 9_000),
            marker("headshot", 18_500),
            marker("assist", 31_000),
            marker("round_win", 40_000),
        ]);
        source
    }

    /// The kinds and times of `markers`.
    fn placed(markers: &[ClipMarker]) -> Vec<(&str, TimeSpan)> {
        markers.iter().map(|marker| (marker.kind.as_str(), marker.at)).collect()
    }

    fn made() -> Made {
        // 2026-11-06 21:30:15 UTC, 22:30:15 local.
        let created = WallTime::from_unix_millis(1_794_000_615_250);
        Made { id: ClipId::from_u128(99), created, local: created.with_offset_minutes(60) }
    }

    fn plan(kind: ClipKind, labels: Labels) -> (ExportPlan, Grid) {
        let grid = Grid::new(FrameRate::fps(30), 45 * 30);
        let mut range = TrimRange::full(&grid);
        range.set_in(TimeSpan::from_secs(10), &grid);
        range.set_out(TimeSpan::from_secs(31), &grid);
        let path =
            Path::new(r"C:\Clips\Counter-Strike 2\Counter-Strike 2 2026-11-06 Auto clip.mp4");
        let plan = ExportPlan::new(
            (&source(kind), path),
            (range, &grid),
            vec![true, false],
            made(),
            labels,
        );
        (plan, grid)
    }

    #[test]
    fn markers_inside_the_kept_range_move_to_its_start_and_the_rest_stay_behind() {
        let (plan, grid) = plan(ClipKind::Auto, Labels::Off);
        assert_eq!(
            placed(&plan.sidecar.markers),
            [("headshot", TimeSpan::from_millis(8_500)), ("assist", TimeSpan::from_secs(21))],
            "the kill before the in point and the round win after the out frame are gone"
        );
        let described: Vec<&str> = plan.sidecar.kinds.iter().map(|kind| kind.id.as_str()).collect();
        assert_eq!(
            described,
            ["headshot", "assist", "kill", "multi_kill"],
            "the kinds of the kept markers, what they count as and its streak; no round win"
        );
        assert_eq!(plan.sidecar.version, SIDECAR_VERSION, "a new file is today's version");
        // The out frame is inclusive: a marker on it stays, one on the next frame does not.
        let on_out = shifted_markers(&[marker("revive", 31_000)], plan.in_at, grid.time(931));
        assert_eq!(on_out.len(), 1);
        let after = shifted_markers(&[marker("revive", 31_034)], plan.in_at, grid.time(931));
        assert_eq!(after, Vec::new());
    }

    #[test]
    fn the_new_sidecar_is_an_export_of_the_source_with_the_kept_tracks() {
        let (plan, grid) = plan(ClipKind::Auto, Labels::Off);
        let sidecar = &plan.sidecar;
        assert_eq!((sidecar.id, sidecar.kind), (ClipId::from_u128(99), ClipKind::Export));
        assert_eq!(sidecar.source_clip, Some(ClipId::from_u128(7)));
        assert_eq!(sidecar.created, made().created);
        assert_eq!(sidecar.duration, grid.time(931) - grid.time(300), "in to the out frame's end");
        assert_eq!(sidecar.audio, [track(AudioTrackKind::Game)], "the muted microphone stays out");
        assert!(!sidecar.favourite && sidecar.trim.is_none() && sidecar.labels.is_empty());
        assert_eq!(
            (sidecar.game_name.as_str(), sidecar.title.as_deref()),
            ("Counter-Strike 2", Some("Mirage"))
        );
        assert_eq!((plan.in_at, plan.out_at), (grid.time(300), grid.time(930)));
    }

    #[test]
    fn the_new_clip_is_named_by_its_moments_beside_the_source() {
        let (plan, _) = plan(ClipKind::Manual, Labels::Off);
        assert_eq!(plan.dir, Path::new(r"C:\Clips\Counter-Strike 2"));
        assert_eq!(plan.stem, "Counter-Strike 2 2026-11-06 22-30-15 Headshot, assist");
    }

    #[test]
    fn a_cut_keeps_the_clip_and_moves_its_markers_to_the_new_first_frame() {
        let grid = Grid::new(FrameRate::fps(30), 45 * 30);
        let mut range = TrimRange::full(&grid);
        range.set_in(TimeSpan::from_secs(10), &grid);
        range.set_out(TimeSpan::from_secs(31), &grid);
        let before = Sidecar {
            trim: Some(Trim { start: TimeSpan::from_secs(10), end: TimeSpan::from_secs(31) }),
            tags: vec!["ace".to_owned()],
            ..source(ClipKind::Auto)
        };
        let plan = CutPlan::new(&before, (range, &grid), vec![true, false], Labels::Record);
        assert_eq!((plan.in_at, plan.out_at), (grid.time(300), grid.time(930)));
        assert_eq!(plan.kept_end, grid.time(931), "the out frame is kept whole");
        let mut cut = before.clone();
        let written = grid.time(931) - grid.time(300);
        plan.apply(&mut cut, &report(plan.in_at, written));
        assert_eq!(
            placed(&cut.markers),
            [("headshot", TimeSpan::from_millis(8_500)), ("assist", TimeSpan::from_secs(21))],
            "the kill before the start and the round win after the end are gone"
        );
        assert!(kinds::find(&cut.kinds, "round_win").is_none(), "nor its kind");
        assert_eq!(cut.duration, written, "the written file's length");
        assert_eq!(cut.began, Some(BEGAN + TimeSpan::from_secs(10)), "ten seconds are gone");
        assert_eq!(cut.audio, [track(AudioTrackKind::Game)], "the microphone was switched off");
        assert_eq!(cut.trim, None, "an older version's trim goes");
        assert_eq!(cut.labels, [Label::Kept], "the user kept the auto clip");
        // Everything else is the clip's own.
        let same = Sidecar {
            markers: before.markers.clone(),
            kinds: before.kinds.clone(),
            audio: before.audio.clone(),
            duration: before.duration,
            began: before.began,
            trim: before.trim,
            labels: Vec::new(),
            ..cut
        };
        assert_eq!(same, before, "id, kind, time, title, favourite and tags stay");
    }

    /// The trimmer's word counts, not the in point: a cut that begins at a keyframe before it keeps more.
    #[test]
    fn every_save_moves_the_films_by_what_the_trim_cut_and_an_export_with_them_has_none() {
        let ms = TimeSpan::from_millis;
        let film = |id, source, shown| {
            Entry::Film(Box::new(Film {
                id: FilmId::from_u32(id),
                of: "beside/video".to_owned(),
                title: "friend".to_owned(),
                on: true,
                round: 0,
                place: Place { x: 8_200, y: 2_000, height: 3_000 },
                size: [1920, 1080],
                shown,
                source,
            }))
        };
        let video = |start| Source::Video { start: ms(start), length: ms(60_000) };
        let films = |start, shown: [i64; 2]| Films {
            all: vec![
                film(1, video(start), None),
                film(2, Source::Picture {}, Some(shown.map(ms))),
            ],
            order: Vec::new(),
        };
        let look =
            InputOverlay { films: films(-1_250, [12_000, 40_000]), ..InputOverlay::default() };
        let source = Sidecar { overlay: Some(look.clone()), ..source(ClipKind::Manual) };
        let grid = Grid::new(FrameRate::fps(30), 45 * 30);
        let mut range = TrimRange::full(&grid);
        range.set_in(TimeSpan::from_secs(10), &grid);
        range.set_out(TimeSpan::from_secs(31), &grid);
        let path = Path::new(r"C:\Clips\cs2\clip.mp4");

        let (span, report) = ((ms(10_000), ms(31_000)), report(ms(9_500), ms(21_500)));
        let new = ExportPlan::new((&source, path), (range, &grid), vec![], made(), Labels::Off);
        let part = ExportPlan::part((&source, path), span, made());
        for mut sidecar in [new.sidecar, part.sidecar] {
            written(&mut sidecar, &report);
            assert_eq!(*sidecar.films(), films(-10_750, [2_500, 21_500]));
        }
        let plan = CutPlan::new(&source, (range, &grid), vec![], Labels::Off);
        let mut cut = source.clone();
        plan.apply(&mut cut, &report);
        assert_eq!(*cut.films(), films(-10_750, [2_500, 21_500]));

        let burnt = OverlayExportPlan::new((&source, path), look.clone(), made());
        let own =
            burnt.sidecar.overlay.as_ref().expect("it follows no look, or they would show again");
        assert!(own.films.is_empty() && burnt.overlay == look, "they are in the picture");
    }

    /// The version 5 fixture of the library's tests: a round of Counter-Strike 2 as the build
    /// before the clips' own kinds wrote it. Saved as a new clip, its kept part is a file of
    /// version 6 that describes its markers and shows the title and marks the source shows.
    #[test]
    fn an_export_of_a_version_5_clip_describes_itself_and_keeps_its_title_and_marks() {
        let dir = TempDir::new("export-version-5");
        let place = |name: &str| {
            let video = dir.path().join(format!("{name}.mp4"));
            fs::write(&video, b"not a real video").unwrap();
            video
        };
        let old = place("round");
        let fixture = include_str!("../../../bsp-store/tests/fixtures/sidecar_v5.json");
        fs::write(old.with_extension("json"), fixture).unwrap();
        let source = library::read_entry(&old).unwrap().sidecar;
        assert_eq!(source.version, 5);
        let grid = Grid::new(FrameRate::fps(60), 30 * 60);
        let whole = TrimRange::full(&grid);
        let plan = ExportPlan::new((&source, &old), (whole, &grid), vec![], made(), Labels::Off);
        let shown = |sidecar: &Sidecar| -> (Option<String>, Vec<Mark>) {
            let marks = sidecar.markers.iter().map(|m| kinds::mark_of(&sidecar.kinds, &m.kind));
            (sidecar.event_title(), marks.collect())
        };
        let new = place("export");
        let own = |name| dir.path().join(name);
        let paths = AppPaths::new(own("config"), own("local"), dir.path().to_path_buf());
        library::write_new(&Catalogue::of(&paths), &plan.sidecar, &new).unwrap();
        let read = library::read_entry(&new).unwrap().sidecar;
        assert_eq!(read, plan.sidecar, "what the file holds is all the clip needs");
        assert_eq!(read.version, SIDECAR_VERSION);
        assert_eq!(shown(&read), shown(&source), "the source's title and marks");
        assert_eq!(read.event_title().as_deref(), Some("2 kills, 1 one-tap"));
        let written = fs::read_to_string(new.with_extension("json")).unwrap();
        assert!(written.contains(r#""kinds""#), "its kinds are in the file: {written}");
        assert!(!written.contains(r#""headshot": true"#), "markers in today's shape: {written}");
        // A part without the round's end leaves the round win's kind behind.
        let mut range = whole;
        range.set_out(TimeSpan::from_secs(15), &grid);
        let part = ExportPlan::new((&source, &old), (range, &grid), vec![], made(), Labels::Off);
        assert!(kinds::find(&part.sidecar.kinds, "round_win").is_none());
        assert!(kinds::find(&part.sidecar.kinds, "one_tap").is_some());
    }

    #[test]
    fn a_cut_to_the_whole_manual_clip_changes_nothing_in_its_sidecar() {
        let grid = Grid::new(FrameRate::fps(30), 45 * 30);
        let clip = source(ClipKind::Manual);
        let whole = TrimRange::full(&grid);
        let plan = CutPlan::new(&clip, (whole, &grid), Vec::new(), Labels::Record);
        let mut cut = clip.clone();
        plan.apply(&mut cut, &report(TimeSpan::ZERO, clip.duration));
        assert_eq!(cut, clip, "every marker and track stays, and a manual clip earns no label");
    }

    #[test]
    fn only_auto_clips_earn_labels_and_only_when_the_owner_opted_in() {
        assert_eq!(plan(ClipKind::Auto, Labels::Record).0.source_label, Some(Label::Kept));
        assert_eq!(plan(ClipKind::Auto, Labels::Off).0.source_label, None);
        assert_eq!(plan(ClipKind::Manual, Labels::Record).0.source_label, None);
        let mut kept = source(ClipKind::Auto);
        kept.labels.push(Label::Kept);
        assert_eq!(verdict(&kept, Label::Kept, Labels::Record), None, "once is enough");
        assert_eq!(verdict(&kept, Label::Deleted, Labels::Record), Some(Label::Deleted));
    }

    #[test]
    fn an_export_with_the_overlay_is_the_whole_source_with_its_layers_off() {
        let mut source = source(ClipKind::Auto);
        source.labels.push(Label::Kept);
        // Regression: a clip that follows its game's look got a copy that follows it too, so what is
        // in the copy's picture was drawn over it once more.
        let mut settings = OverlaySettings::default();
        settings.set_for_game(&source.game, InputOverlay { on: true, ..InputOverlay::default() });
        let overlay = settings.of_clip(&source).clone();
        assert!(source.overlay.is_none() && overlay.on);
        let video = Path::new(r"C:\Clips\cs2\clip.mp4");
        let plan = OverlayExportPlan::new((&source, video), overlay.clone(), made());
        let new = &plan.sidecar;
        assert_eq!((new.id, new.kind), (made().id, ClipKind::Export));
        assert_eq!(new.source_clip, Some(source.id));
        assert_eq!(new.created, made().created);
        assert!(!new.favourite && new.labels.is_empty() && new.copies.is_empty());
        assert_eq!(plan.overlay, overlay, "what is burnt in");
        assert_eq!(settings.of_clip(new), &InputOverlay { on: false, ..overlay });
        assert_eq!((&new.markers, &new.audio), (&source.markers, &source.audio), "the whole clip");
        assert_eq!((new.duration, &new.title), (source.duration, &source.title));
        assert_eq!(new.began, source.began, "of the same first picture");
        assert_eq!(plan.dir, Path::new(r"C:\Clips\cs2"));
    }
}
