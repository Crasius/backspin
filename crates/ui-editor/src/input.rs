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
//! - **The saves** carry the track ([`Carried`]): the lossless cut of the companion beside the new
//!   video, where `bsp_store::library` finds it. The parts of a long recording share one opening of
//!   it. The user may remove the track meanwhile, and no part written after that has any of it.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::Path;
use std::sync::mpsc::Sender;

use backspin_contract::input::About;
use bsp_i18n::{Kept, t, text};
use bsp_input::file::{ChunkIndex, Cutter, Overview, ReadError};
use bsp_input::shared;
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_store::library::input::{input_path, while_there};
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

/// Whether the clip whose video is `video` has an input track beside it.
pub fn has_track(video: &Path) -> bool {
    input_path(video).is_file()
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
pub struct Carried<'a> {
    clip: ClipId,
    video: &'a Path,
    track: Option<Cutter<BufReader<File>>>,
}

impl<'a> Carried<'a> {
    pub fn of(clip: ClipId, video: &'a Path) -> Self {
        Self { clip, video, track: None }
    }

    /// Writes the part of the track that belongs to the cut of `duration` from `in_at` beside the
    /// new video `dst`. A clip without a track has nothing to carry. A failure leaves no file
    /// beside `dst`.
    pub fn cut_beside(
        &mut self,
        dst: &Path,
        in_at: TimeSpan,
        duration: TimeSpan,
    ) -> Result<(), ReadError> {
        let (clip, video) = (self.clip, self.video);
        let path = input_path(dst);
        let carried = while_there(clip, video, || self.write(&path, in_at, in_at + duration));
        let written = carried?.unwrap_or(Ok(()));
        if written.is_err() {
            remove(&path);
        }
        written
    }

    fn write(&mut self, path: &Path, in_at: TimeSpan, out_at: TimeSpan) -> Result<(), ReadError> {
        let track = match &mut self.track {
            Some(track) => track,
            none => none.insert(Cutter::open(reader(self.video)?)?),
        };
        let file = BufWriter::new(File::create(path)?);
        Ok(track.cut(file, in_at, out_at)?.flush()?)
    }
}

/// Removes the cut track beside `video` after a save that failed; a clip without one has none.
pub fn remove_beside(video: &Path) {
    remove(&input_path(video));
}

fn remove(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "editor: a cut input track stays in the clip's folder");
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
    use bsp_input::file;
    use bsp_media::test_support::TempDir;

    use super::*;

    #[test]
    fn a_save_carries_the_cut_track_and_a_clip_without_one_carries_nothing() {
        let dir = TempDir::new("input-cut-beside");
        let (source, dst) = (dir.path().join("clip.mp4"), dir.path().join("clip (2).mp4"));
        let (from, length) = (TimeSpan::from_secs(2), TimeSpan::from_secs(3));
        let cut = || Carried::of(ClipId::from_u128(7), &source).cut_beside(&dst, from, length);
        cut().unwrap();
        assert!(!has_track(&dst), "no track, nothing carried");

        let whole = bsp_input::synthetic::file(13, 3);
        fs::write(input_path(&source), &whole).unwrap();
        assert!(has_track(&source));
        cut().unwrap();
        let part = fs::read(input_path(&dst)).unwrap();
        assert!(part.len() < whole.len(), "the cut is shorter");
        let index = ChunkIndex::scan(&mut io::Cursor::new(&part)).unwrap();
        assert_eq!(index.header().lead_ms, file::LEAD_MS, "its own lead before its first frame");
        assert!(index.end_ms() <= file::LEAD_MS + 3_000 + file::MAX_CHUNK_MS + 1);

        fs::write(input_path(&source), b"not a track").unwrap();
        let error = cut().unwrap_err();
        assert!(!has_track(&dst), "a failure leaves no file: {error}");
        assert!(cut_sentence(&error).said().contains("could not be cut"));
    }

    /// The parts of a recording are the ones that an opening per part makes. Once the user removed
    /// the track no later part has any of it, though the file is still open here.
    #[test]
    fn the_parts_share_one_opening_and_none_has_what_was_removed_before_it() {
        let dir = TempDir::new("input-parts");
        let source = dir.path().join("recording.mp4");
        fs::write(input_path(&source), bsp_input::synthetic::file(13, 30)).unwrap();
        let (clip, length) = (ClipId::from_u128(7), TimeSpan::from_secs(4));
        let mut all = Carried::of(clip, &source);
        for at in [0, 9, 3, 25] {
            let from = TimeSpan::from_secs(at);
            let (own, alone) =
                (dir.join(&format!("{at}.mp4")), dir.join(&format!("{at} alone.mp4")));
            all.cut_beside(&own, from, length).unwrap();
            Carried::of(clip, &source).cut_beside(&alone, from, length).unwrap();
            let read = |video: &Path| fs::read(input_path(video)).unwrap();
            assert!(read(&own) == read(&alone), "the part at {at} s");
        }

        fs::remove_file(input_path(&source)).unwrap();
        let late = dir.join("late.mp4");
        all.cut_beside(&late, TimeSpan::from_secs(1), length).unwrap();
        assert!(!has_track(&late), "the user removed it");
    }
}
