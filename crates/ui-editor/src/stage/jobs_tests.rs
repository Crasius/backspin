//! The parts of a recording on the disk, while something else happens to it.

use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};

use bsp_media::test_support::{TempDir, write_clip};
use bsp_model::clip::{AudioTrackKind, ClipKind};
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::library::input::input_path;

use super::*;
use crate::logic::export::Made;
use crate::logic::export::tests::source;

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
    clip: ClipEntry,
    plans: Vec<ExportPlan>,
}

impl Split {
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let video = dir.path().join("recording.mp4");
        write_clip(&video, &[AudioTrackKind::Game], None);
        fs::write(input_path(&video), bsp_input::synthetic::file(13, 3)).unwrap();
        let clip = library::write_new(&recording(ClipKind::Recording), &video).unwrap();
        let created = WallTime::from_unix_millis(0);
        let part = |at| {
            let made = Made { id: unique(), created, local: created };
            let range = (TimeSpan::from_secs(at), TimeSpan::from_secs(at + 1));
            ExportPlan::part((&clip.sidecar, &video), range, made)
        };
        let plans = [0, 1, 2].map(part).into();
        Self { dir, clip, plans }
    }

    /// Makes the parts; `made` hears each of them.
    fn run(&self, made: &mut dyn FnMut(ClipEntry)) -> Result<(), Kept> {
        let own = |name| self.dir.path().join(name);
        let paths = AppPaths::new(own("config"), own("local"), self.dir.path().to_path_buf());
        let export: Exporter = Arc::new(|_, _| Err(ExportFailure::Other));
        DiskFiles { paths, export }.save_parts(self.plans.clone(), &self.clip.video_path, made)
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
            library::rename(&split.clip, "Another name").unwrap();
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
    library::rename(&split.clip, "Another name").unwrap();
    let other = &split.clip.video_path;
    write_clip(other, &[AudioTrackKind::Game, AudioTrackKind::Microphone], None);
    library::write_new(&recording(ClipKind::Recording), other).unwrap();
    let mut parts = Vec::new();
    let mut made = |part: ClipEntry| {
        let tracks = bsp_media::probe(&part.video_path).unwrap().audio.len();
        parts.push((tracks, input_path(&part.video_path).exists()));
    };
    split.run(&mut made).unwrap();
    assert_eq!(parts, [(1, true); 3]);
}

/// Regression: a part whose sidecar or input did not get its place left its video, which is no clip and
/// took the name from the next try.
#[test]
fn a_part_that_fails_leaves_none_of_its_files() {
    let split = Split::new("split-fails");
    let mut in_the_way = None;
    let mut made = |part: ClipEntry| {
        let name = part.video_path.file_stem().unwrap().to_str().unwrap();
        let next =
            part.video_path.with_file_name(format!("{name} (2).{}", library::input::EXTENSION));
        fs::create_dir(&next).unwrap();
        assert!(in_the_way.replace(next).is_none(), "only the first is made");
    };
    let said = split.run(&mut made).unwrap_err();
    assert_eq!(said.said(), "The trimmed clip could not be saved. Check the drive and try again.");

    let in_the_way = in_the_way.unwrap();
    let is_of_it =
        |own: &std::path::PathBuf| *own != in_the_way && own.to_string_lossy().contains("(2)");
    let left = fs::read_dir(split.dir.path()).unwrap().map(|own| own.unwrap().path());
    assert_eq!(left.filter(is_of_it).collect::<Vec<_>>(), Vec::<std::path::PathBuf>::new());
}
