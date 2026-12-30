//! The open clip's input track (`bsp_input`): what the stage holds of the companion file
//! `<stem>.bspinput` and the work on it off the UI thread.
//!
//! - **Whether a clip has one** is one look at the folder when the clip opens ([`has_track`]),
//!   so the page stands in its final layout from its first frame (the lane and the Overlay
//!   section are there only for a clip with input data). Nothing is read on the UI thread.
//! - **Opening** ([`open`]) runs on a worker: one pass over the track for the lane (the mouse's
//!   speed in [`LANE_STEPS`] steps over the video's length, the clicks and key presses) and for
//!   what the overlay's inspector says of the track. The overlay's parts are drawn by add-ons,
//!   which ask the host for the track. A file this build cannot read is a state ([`Unreadable`]),
//!   not an error: the clip plays without its layer and the section says why.
//! - **The saves** carry the track ([`Carried`]): a lossless cut of the companion, which
//!   `bsp_store::library` puts beside the new video. The parts of a long recording share one opening
//!   of it. The user may remove the track meanwhile, and no part begun after that reads any of it;
//!   one that was being cut goes (`bsp_store::library::input`).

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use backspin_contract::input::About;
use bsp_i18n::{Kept, t, text};
use bsp_input::file::{ChunkIndex, Cutter, Overview, ReadError};
use bsp_input::shared;
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::input::{Part, Source, input_path, track_of};
use ui_base::runtime::Spawner;

use crate::stage::jobs::Done;

/// The lane's steps of time: about one per two points of the strip at 1440 by 900 (ours).
pub const LANE_STEPS: usize = 600;

/// Why a clip's input track does not show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// Made by a newer version of the app.
    Newer,
    /// Not a track, or the drive failed.
    Damaged,
}

impl Unreadable {
    fn of(error: &ReadError) -> Self {
        match error {
            ReadError::Newer { .. } => Self::Newer,
            ReadError::Io(_) | ReadError::NotATrack => Self::Damaged,
        }
    }

    /// The reason in a plain sentence.
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Newer => t!("input.newer"),
            Self::Damaged => t!("input.damaged"),
        }
    }
}

/// A readable track as the stage holds it.
pub struct Ready {
    pub overview: Overview,
    /// What the overlay's parts are told of the track.
    pub about: About,
}

/// What a job read of a track, or why there is nothing.
pub type Arrived = Result<Box<Ready>, Unreadable>;

/// Whether the clip of `entry` has an input track beside it.
pub fn has_track(entry: &ClipEntry) -> bool {
    track_of(entry).is_some_and(|track| track.is_file())
}

fn reader(video: &Path) -> io::Result<BufReader<File>> {
    File::open(input_path(video)).map(BufReader::new)
}

/// Track time in milliseconds of the video time `at` behind a lead of `lead_ms`.
fn track_ms(at: TimeSpan, lead_ms: u32) -> u32 {
    u32::try_from(at.as_millis().max(0)).unwrap_or(u32::MAX).saturating_add(lead_ms)
}

/// Opens the track of clip `id` beside `video`, which is `duration` long (module doc, Opening).
pub fn open(
    id: ClipId,
    video: &Path,
    duration: TimeSpan,
    (spawner, done): (&Spawner, &Sender<Done>),
) {
    let (video, done) = (video.to_path_buf(), done.clone());
    spawner.spawn(move || {
        let arrived = read_open(&video, duration).map(Box::new).map_err(|error| {
            tracing::warn!(%error, "editor: the clip's input track was not opened");
            Unreadable::of(&error)
        });
        // The editor is gone when nobody listens.
        let _editor_gone = done.send(Done::Input { id, arrived });
    });
}

fn read_open(video: &Path, duration: TimeSpan) -> Result<Ready, ReadError> {
    let mut src = reader(video)?;
    let index = ChunkIndex::scan(&mut src)?;
    let lead_ms = index.header().lead_ms;
    let span_ms = (lead_ms, track_ms(duration, lead_ms));
    let overview = Overview::scan(&index, &mut src, span_ms, LANE_STEPS)?;
    let about = shared::about(&overview);
    Ok(Ready { overview, about })
}

/// Where the open clip's track stands.
pub enum State {
    /// The clip has none: only what an add-on draws without one can stand over it.
    Missing(Box<Ready>),
    Loading,
    Ready(Box<Ready>),
    Unreadable(Unreadable),
}

/// The open clip's input track (module doc).
pub struct Layer {
    pub state: State,
}

impl Layer {
    /// For a clip without a track.
    pub fn missing() -> Self {
        let nothing = Ready { overview: Overview::default(), about: About::default() };
        Self { state: State::Missing(Box::new(nothing)) }
    }

    pub const fn has_track(&self) -> bool {
        !matches!(self.state, State::Missing(_))
    }

    /// The track of clip `id` beside `video`, being opened.
    pub fn open(
        id: ClipId,
        video: &Path,
        duration: TimeSpan,
        jobs: (&Spawner, &Sender<Done>),
    ) -> Self {
        open(id, video, duration, jobs);
        Self { state: State::Loading }
    }

    pub fn ready(&self) -> Option<&Ready> {
        match &self.state {
            State::Ready(ready) | State::Missing(ready) => Some(ready),
            State::Loading | State::Unreadable(_) => None,
        }
    }

    /// Takes what a job sent.
    pub fn arrived(&mut self, arrived: Arrived) {
        self.state = arrived.map_or_else(State::Unreadable, State::Ready);
    }
}

/// The track of a clip whose parts are saved, opened at the first of them (module doc, The saves).
pub struct Carried {
    pub source: Source,
    cutter: Option<Cutter<BufReader<File>>>,
}

impl Carried {
    /// The one of `clip`, whose video was at `video` in `library`.
    pub fn of(library: Arc<Catalogue>, clip: ClipId, video: &Path) -> Self {
        Self { source: Source::of(library, clip, video), cutter: None }
    }

    /// The part of the track that belongs to the cut of `duration` from `in_at`, for the new clip at
    /// `dst`; `None` for a clip that has no track, or none any more.
    pub fn cut(
        &mut self,
        dst: &Path,
        in_at: TimeSpan,
        duration: TimeSpan,
    ) -> Result<Option<Part>, ReadError> {
        let Some(track) = self.source.track()? else { return Ok(None) };
        let cutter = match &mut self.cutter {
            Some(cutter) => cutter,
            none => none.insert(Cutter::open(BufReader::new(track.try_clone()?))?),
        };
        let part = Part::new(dst)?;
        cutter.cut(BufWriter::new(part.file()), in_at, in_at + duration)?.flush()?;
        Ok(Some(part))
    }
}

/// The user's sentence for a track that could not be carried into a save (UW-03).
pub fn cut_sentence(error: &ReadError) -> Kept {
    tracing::warn!(%error, "editor: the clip's input track was not cut");
    match Unreadable::of(error) {
        Unreadable::Newer => text!("input.cut_newer").into(),
        Unreadable::Damaged => text!("input.cut_damaged").into(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use bsp_input::file;
    use bsp_media::test_support::TempDir;
    use bsp_model::clip::ClipKind;
    use bsp_store::AppPaths;
    use bsp_store::library::{ClipEntry, write_new};

    use super::*;
    use crate::stage::jobs::tests::recording;

    /// The library whose clips folder is `dir`.
    fn library(dir: &TempDir) -> Arc<Catalogue> {
        let own = |name| dir.path().join(name);
        Catalogue::of(&AppPaths::new(own("config"), own("local"), dir.path().to_path_buf()))
    }

    /// A clip in `dir`, of which only the sidecar and the track matter.
    fn clip(dir: &TempDir) -> ClipEntry {
        let video = dir.path().join("clip.mp4");
        fs::write(&video, b"a video").unwrap();
        write_new(&library(dir), &recording(ClipKind::Auto), &video).unwrap()
    }

    /// The track of `clip`, as a save asks for it.
    fn carried(clip: &ClipEntry, dir: &TempDir) -> Carried {
        Carried::of(library(dir), clip.id, &clip.video_path)
    }

    /// The part `from` to `from + 4 s` as the bytes of its file.
    fn bytes_of(track: &mut Carried, dst: &Path, from: i64) -> Option<Vec<u8>> {
        let (from, length) = (TimeSpan::from_secs(from), TimeSpan::from_secs(4));
        let part = track.cut(dst, from, length).unwrap()?;
        Some(fs::read(part.path()).unwrap())
    }

    fn files(dir: &TempDir) -> Vec<PathBuf> {
        fs::read_dir(dir.path()).unwrap().map(|own| own.unwrap().path()).collect()
    }

    #[test]
    fn a_save_carries_the_cut_track_and_a_clip_without_one_carries_nothing() {
        let dir = TempDir::new("input-cut-beside");
        let (clip, dst) = (clip(&dir), dir.path().join("clip (2).mp4"));
        let source = clip.video_path.clone();
        let none = bytes_of(&mut carried(&clip, &dir), &dst, 2);
        assert_eq!(none, None, "no track, nothing carried");

        let whole = bsp_input::synthetic::file(13, 3);
        fs::write(input_path(&source), &whole).unwrap();
        assert!(has_track(&clip));
        let mut removed = clip.clone();
        removed.sidecar.input_removed = true;
        assert!(!has_track(&removed), "whatever lies there");
        let all = files(&dir);
        let part = bytes_of(&mut carried(&clip, &dir), &dst, 0).unwrap();
        assert!(part.len() < whole.len() + 1, "the cut is no longer than the whole");
        let index = ChunkIndex::scan(&mut io::Cursor::new(&part)).unwrap();
        assert_eq!(index.header().lead_ms, file::LEAD_MS, "its own lead before its first frame");
        assert!(index.end_ms() <= file::LEAD_MS + 4_000 + file::MAX_CHUNK_MS + 1);
        assert_eq!(files(&dir), all, "a part nobody took is gone");

        fs::write(input_path(&source), b"not a track").unwrap();
        let mut broken = carried(&clip, &dir);
        let error = broken.cut(&dst, TimeSpan::ZERO, TimeSpan::from_secs(1)).unwrap_err();
        assert_eq!(files(&dir), all, "a failure leaves no file: {error}");
        assert!(cut_sentence(&error).said().contains("could not be cut"));
    }

    /// The parts of a recording are the ones that an opening per part makes.
    #[test]
    fn the_parts_share_one_opening() {
        let dir = TempDir::new("input-parts");
        let (clip, dst) = (clip(&dir), dir.path().join("part.mp4"));
        fs::write(input_path(&clip.video_path), bsp_input::synthetic::file(13, 30)).unwrap();
        let mut all = carried(&clip, &dir);
        for at in [0, 9, 3, 25] {
            let own = bytes_of(&mut all, &dst, at);
            assert!(own.is_some());
            assert!(own == bytes_of(&mut carried(&clip, &dir), &dst, at), "at {at} s");
        }
    }
}
