//! The parts of a recording on the disk, while something else happens to it.

use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};

use bsp_media::test_support::{TempDir, write_clip};
use bsp_model::clip::overlay::Place;
use bsp_model::clip::overlay::films::{Entry, Film, FilmId, Films, Source as Kind};
use bsp_model::clip::{AudioTrackKind, ClipKind, InputOverlay};
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::AppPaths;
use bsp_store::library::films::film_path;
use bsp_store::library::input::input_path;

use super::*;
use crate::logic::export::tests::{BEGAN, source};
use crate::logic::export::{Made, OverlayExportPlan};
use crate::overlay_export::ExportDone;

/// An id no other test of any process has: the clips' locks are the session's.
fn unique() -> ClipId {
    static MADE: AtomicU32 = AtomicU32::new(1);
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    ClipId::from_u128(u128::from(std::process::id()) << 96 | u128::from(made) << 32 | 7)
}

/// The details of a recording with an overlay of its own.
pub(crate) fn recording(kind: ClipKind) -> Sidecar {
    let overlay = Some(InputOverlay { on: true, ..InputOverlay::default() });
    Sidecar { id: unique(), overlay, ..source(kind) }
}

/// A recording of three seconds with its input in a folder of its own, and the plans of its parts of
/// a second each.
struct Split {
    dir: TempDir,
    library: Arc<Catalogue>,
    shelf: Shelf,
    clip: ClipEntry,
    plans: Vec<ExportPlan>,
}

impl Split {
    fn new(name: &str) -> Self {
        Self::of(name, &recording(ClipKind::Recording))
    }

    fn of(name: &str, details: &Sidecar) -> Self {
        let dir = TempDir::new(name);
        let own = |name| dir.path().join(name);
        let paths = AppPaths::new(own("config"), own("local"), dir.path().to_path_buf());
        let library = Catalogue::of(&paths);
        let shelf = Shelf::of(&paths);
        let video = dir.path().join("recording.mp4");
        write_clip(&video, &[AudioTrackKind::Game], None);
        fs::write(input_path(&video), bsp_input::synthetic::file(13, 3)).unwrap();
        let clip = library::write_new(&library, details, &video).unwrap();
        let created = WallTime::from_unix_millis(0);
        let part = |at| {
            let made = Made { id: unique(), created, local: created };
            let range = (TimeSpan::from_secs(at), TimeSpan::from_secs(at + 1));
            ExportPlan::part((&clip.sidecar, &video), range, made)
        };
        let plans = [0, 1, 2].map(part).into();
        Self { dir, library, shelf, clip, plans }
    }

    /// The editor's writes in this folder, which export through `export`.
    fn files(&self, export: Exporter) -> DiskFiles {
        DiskFiles { library: Arc::clone(&self.library), shelf: self.shelf.clone(), export }
    }

    /// Makes the parts; `made` hears each of them.
    fn run(&self, made: &mut dyn FnMut(ClipEntry)) -> Result<(), Kept> {
        let files = self.files(Arc::new(|_, _| Err(ExportFailure::Other)));
        files.save_parts(self.plans.clone(), &self.clip.video_path, made)
    }

    /// Cuts the recording, or what is left of it, down to what follows `start`; the in point lies
    /// `inside` the frame that shows there.
    fn cut(&self, clip: &ClipEntry, start: TimeSpan, inside: TimeSpan) -> ClipEntry {
        let end = clip.sidecar.duration;
        let (in_at, keep_audio) = (start + inside, vec![true]);
        let plan = CutPlan { in_at, out_at: end, kept_end: end, keep_audio, label: None };
        self.files(Arc::new(|_, _| Err(ExportFailure::Other))).cut(clip, &plan).unwrap()
    }

    /// Saves the recording with its overlay through `export`.
    fn with_overlay(&self, export: Exporter) -> Result<ClipEntry, ExportFailure> {
        let created = WallTime::from_unix_millis(0);
        let made = Made { id: unique(), created, local: created };
        let of = (&self.clip.sidecar, self.clip.video_path.as_path());
        let plan = OverlayExportPlan::new(of, InputOverlay::default(), made);
        let watch = ExportWatch::new(|| {});
        self.files(export).export_overlay(plan, &self.clip.video_path, &watch)
    }
}

/// Regression: a recording that got another name while it was split left the parts after that without
/// their input.
#[test]
fn the_parts_of_a_recording_that_is_renamed_meanwhile_keep_their_input() {
    let split = Split::new("split-renamed");
    let mut parts = Vec::new();
    let mut made = |part: ClipEntry| {
        if parts.is_empty() {
            library::rename(&split.library, &split.clip, "Another name").unwrap();
        }
        parts.push((input_path(&part.video_path).exists(), part.sidecar.overlay.is_some()));
    };
    split.run(&mut made).unwrap();
    assert_eq!(parts, [(true, true); 3]);
}

/// Regression: a recording that got another name before its split began, and whose old name another one
/// has by then, was split into parts of that other one's video with its own details and input.
#[test]
fn a_split_is_of_the_recording_it_was_planned_for() {
    let split = Split::new("split-replaced");
    library::rename(&split.library, &split.clip, "Another name").unwrap();
    let other = &split.clip.video_path;
    write_clip(other, &[AudioTrackKind::Game, AudioTrackKind::Microphone], None);
    library::write_new(&split.library, &recording(ClipKind::Recording), other).unwrap();
    let mut parts = Vec::new();
    let mut made = |part: ClipEntry| {
        let tracks = bsp_media::probe(&part.video_path).unwrap().audio.len();
        parts.push((tracks, input_path(&part.video_path).exists()));
    };
    split.run(&mut made).unwrap();
    assert_eq!(parts, [(1, true); 3]);
}

/// What is cut out of a clip begins with a later picture, by what is really gone: the parts of a
/// recording, and two cuts of one clip in a row, neither at a keyframe and both within a frame. A clip
/// that does not know when it began does not learn it by that.
#[test]
fn what_is_cut_out_of_a_clip_says_when_its_first_picture_was_taken() {
    let millis = TimeSpan::from_millis;
    for began in [Some(BEGAN), None] {
        let split = Split::of("began", &Sidecar { began, ..recording(ClipKind::Recording) });
        let after = |cut| began.map(|own| own + millis(cut));
        let mut parts = Vec::new();
        split.run(&mut |part| parts.push(part.sidecar.began)).unwrap();
        assert_eq!(parts, [after(0), after(1_000), after(2_000)]);
        // 30 frames a second and a keyframe each second: frame 12, then frame 9 of the rest.
        let once = split.cut(&split.clip, millis(400), millis(20));
        let twice = split.cut(&once, millis(300), millis(1));
        let told = [&once, &twice].map(|own| (own.sidecar.began, own.sidecar.duration));
        assert_eq!(told, [(after(400), millis(2_600)), (after(700), millis(2_300))]);
        assert_eq!(library::read_entry(&twice.video_path).unwrap(), twice, "as its file says");
    }
}

/// The films over a clip stay with the pictures they lie over, in the new clips and in the clip itself, and
/// each has its file as long as anything of it shows. Neither cut begins at a keyframe.
#[test]
fn what_is_cut_out_of_a_clip_keeps_the_films_that_show_in_it() {
    let millis = TimeSpan::from_millis;
    let film = |id, start, length| {
        Entry::Film(Box::new(Film {
            id: FilmId::from_u32(id),
            of: "beside/video".to_owned(),
            title: "friend".to_owned(),
            on: true,
            round: 0,
            place: Place { x: 8_200, y: 2_000, height: 3_000 },
            size: [1920, 1080],
            shown: None,
            source: Kind::Video { start: millis(start), length: millis(length) },
        }))
    };
    let films = Films { all: vec![film(1, -500, 60_000), film(2, 0, 600)], order: Vec::new() };
    let look = InputOverlay { films, ..InputOverlay::default() };
    let split =
        Split::of("films", &Sidecar { overlay: Some(look), ..recording(ClipKind::Recording) });
    let beside = |clip: &ClipEntry, id| film_path(&clip.video_path, FilmId::from_u32(id));
    for id in [1, 2] {
        fs::write(beside(&split.clip, id), id.to_string()).unwrap();
    }
    // Each film a clip names, with where it begins, and the ones whose file is there.
    let told = |clip: &ClipEntry| {
        let start = |film: &Film| match film.source {
            Kind::Video { start, .. } => start,
            Kind::Picture {} => panic!("a video"),
        };
        let named: Vec<_> =
            clip.sidecar.films().iter().map(|film| (film.id, start(film))).collect();
        let there: Vec<_> = [1, 2].into_iter().filter(|id| beside(clip, *id).exists()).collect();
        (named, there)
    };
    let first = |start| (FilmId::from_u32(1), millis(start));
    let second = |start| (FilmId::from_u32(2), millis(start));

    let mut parts = Vec::new();
    split.run(&mut |part| parts.push(told(&part))).unwrap();
    let whole = (vec![first(-500), second(0)], vec![1, 2]);
    let rest = |start| (vec![first(start)], vec![1]);
    assert_eq!(parts, [whole, rest(-1_500), rest(-2_500)]);

    let once = split.cut(&split.clip, millis(400), millis(20));
    assert_eq!(told(&once), (vec![first(-900), second(-400)], vec![1, 2]));
    let twice = split.cut(&once, millis(300), millis(1));
    assert_eq!(told(&twice), rest(-1_200));
    assert_eq!(fs::read(beside(&twice, 1)).unwrap(), b"1");
}

/// An exporter that copies the clip, as the worker does it: by its name.
fn copies(job: &OverlayExport) -> Result<ExportDone, ExportFailure> {
    fs::copy(&job.source, job.name.video()).map_err(|_| ExportFailure::Source)?;
    Ok(ExportDone { duration: TimeSpan::from_secs(3) })
}

/// Regression: "Save with overlay" of a clip that had got another name found no video, or took the one
/// of the clip that had the old name by then.
#[test]
fn a_save_with_the_overlay_is_of_the_clip_it_was_planned_for() {
    let split = Split::new("overlay-replaced");
    let whole = fs::read(&split.clip.video_path).unwrap();
    library::rename(&split.library, &split.clip, "Another name").unwrap();
    let other = &split.clip.video_path;
    fs::write(other, b"another clip").unwrap();
    library::write_new(&split.library, &recording(ClipKind::Recording), other).unwrap();
    let new = split.with_overlay(Arc::new(|job, _| copies(job))).unwrap();
    assert_eq!(new.sidecar.source_clip, Some(split.clip.id));
    assert!(fs::read(&new.video_path).unwrap() == whole, "the clip's own video");
}

/// Regression: the worker reads the clip by its name. What it made while another clip had that one
/// became a clip of the first.
#[test]
fn a_save_with_the_overlay_during_which_another_clip_got_the_name_is_no_clip() {
    let split = Split::new("overlay-renamed");
    let (library, clip) = (Arc::clone(&split.library), split.clip.clone());
    let before = fs::read_dir(split.dir.path()).unwrap().count();
    let export: Exporter = Arc::new(move |job, _| {
        library::rename(&library, &clip, "Another name").unwrap();
        fs::write(&clip.video_path, b"another clip").unwrap();
        library::write_new(&library, &recording(ClipKind::Recording), &clip.video_path).unwrap();
        copies(job)
    });
    assert_eq!(split.with_overlay(export).unwrap_err(), ExportFailure::Renamed);
    // The other clip came with a video and a sidecar.
    assert_eq!(
        fs::read_dir(split.dir.path()).unwrap().count(),
        before + 2,
        "nothing of the export"
    );
    let gone = split.with_overlay(Arc::new(|_, _| Err(ExportFailure::Cancelled)));
    assert_eq!(gone.unwrap_err(), ExportFailure::Cancelled, "the clip itself is found again");
}

/// Regression: a part whose sidecar or input did not get its place left its video, which is no clip and
/// took the name from the next try.
#[test]
fn a_part_that_fails_leaves_none_of_its_files() {
    for has_input in [true, false] {
        let mut split = Split::new("split-fails");
        // A video may have this name. The hidden ones its input and its sidecar are written under are
        // longer than Windows takes.
        let stem = "long".repeat(60);
        split.plans[1].stem.clone_from(&stem);
        if !has_input {
            fs::remove_file(input_path(&split.clip.video_path)).unwrap();
        }
        let mut count = 0;
        split.run(&mut |_| count += 1).unwrap_err();
        assert_eq!(count, 1, "only the first is made");
        let left = fs::read_dir(split.dir.path()).unwrap().map(|own| own.unwrap().path());
        let is_of_it = |own: &std::path::PathBuf| own.to_string_lossy().contains(&stem);
        assert_eq!(left.filter(is_of_it).count(), 0, "with input: {has_input}");
    }
}
