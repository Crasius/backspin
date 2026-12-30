//! The parts of a recording on the disk, while something else happens to it.

use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};

use bsp_media::test_support::{TempDir, write_clip};
use bsp_model::clip::{AudioTrackKind, ClipKind};
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::AppPaths;
use bsp_store::library::input::input_path;

use super::*;
use crate::logic::export::tests::source;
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
    clip: ClipEntry,
    plans: Vec<ExportPlan>,
}

impl Split {
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let own = |name| dir.path().join(name);
        let paths = AppPaths::new(own("config"), own("local"), dir.path().to_path_buf());
        let library = Catalogue::of(&paths);
        let video = dir.path().join("recording.mp4");
        write_clip(&video, &[AudioTrackKind::Game], None);
        fs::write(input_path(&video), bsp_input::synthetic::file(13, 3)).unwrap();
        let clip = library::write_new(&library, &recording(ClipKind::Recording), &video).unwrap();
        let created = WallTime::from_unix_millis(0);
        let part = |at| {
            let made = Made { id: unique(), created, local: created };
            let range = (TimeSpan::from_secs(at), TimeSpan::from_secs(at + 1));
            ExportPlan::part((&clip.sidecar, &video), range, made)
        };
        let plans = [0, 1, 2].map(part).into();
        Self { dir, library, clip, plans }
    }

    /// Makes the parts; `made` hears each of them.
    fn run(&self, made: &mut dyn FnMut(ClipEntry)) -> Result<(), Kept> {
        let export: Exporter = Arc::new(|_, _| Err(ExportFailure::Other));
        let files = DiskFiles { library: Arc::clone(&self.library), export };
        files.save_parts(self.plans.clone(), &self.clip.video_path, made)
    }

    /// Saves the recording with its overlay through `export`.
    fn with_overlay(&self, export: Exporter) -> Result<ClipEntry, ExportFailure> {
        let created = WallTime::from_unix_millis(0);
        let made = Made { id: unique(), created, local: created };
        let of = (&self.clip.sidecar, self.clip.video_path.as_path());
        let plan = OverlayExportPlan::new(of, InputOverlay::default(), made);
        let watch = ExportWatch::new(|| {});
        let files = DiskFiles { library: Arc::clone(&self.library), export };
        files.export_overlay(plan, &self.clip.video_path, &watch)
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
