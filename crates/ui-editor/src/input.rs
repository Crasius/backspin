//! The open clip's input track (`bsp_input`): what the stage holds of the companion file
//! `<stem>.bspinput` and the work on it off the UI thread.
//!
//! - **Whether a clip has one** is one look at the folder when the clip opens ([`has_track`]),
//!   so the page stands in its final layout from its first frame (the lane and the Overlay
//!   section are there only for a clip with input data). Nothing is read on the UI thread.
//! - **Opening** ([`open`]) runs on a worker: the chunk index and one pass over the track for
//!   the lane (the mouse's speed in [`LANE_STEPS`] steps over the video's length, the clicks,
//!   the automatic sensitivity). A file this build cannot read is a state ([`Unreadable`]),
//!   not an error: the clip plays without its layer and the section says why.
//! - **Spans.** The pad at a time needs the samples of the few seconds before it
//!   (`bsp_input::look::HISTORY_MS`). A track of at most [`WHOLE_MS`] is loaded whole; a longer
//!   one in spans around the playhead ([`Layer::want`]): [`BEHIND_MS`] before it to
//!   [`AHEAD_MS`] after it, asked for again once the playhead comes within [`REFILL_MS`] of the
//!   span's end or leaves it (a seek). One request runs at a time and a newer one outdates it
//!   ([`Layer::arrived`]). Until a span covers the playhead the pad shows its backdrop alone.
//! - **The saves** carry the track ([`cut_beside`]): the lossless cut of the companion beside
//!   the new video, where `bsp_store::library` finds it.
//!
//! Memory `[untested]`: a span holds at most 26 s of a 1 kHz mouse (12 bytes a sample in memory,
//! about 310 KB) and the keys and depths of that time; a track loaded whole about 1.5 MB.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use bsp_input::Track;
use bsp_input::file::{self, ChunkIndex, Overview, ReadError};
use bsp_input::look::HISTORY_MS;
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_store::library::input::input_path;
use ui_base::runtime::Spawner;
use ui_overlay::Source;

use crate::stage::jobs::Done;

/// The lane's steps of time: about one per two points of the strip at 1440 by 900 (ours).
pub const LANE_STEPS: usize = 600;
/// The longest track loaded whole (ours).
const WHOLE_MS: u32 = 120_000;
/// A span's reach before and after the playhead, and how near its end a new one is asked for.
const BEHIND_MS: u32 = HISTORY_MS + 1_000;
const AHEAD_MS: u32 = 20_000;
const REFILL_MS: u32 = 5_000;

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
    pub const fn sentence(self) -> &'static str {
        match self {
            Self::Newer => "Made by a newer version of Backspin.",
            Self::Damaged => "The input data could not be read.",
        }
    }
}

/// An opened track.
pub struct Opened {
    pub index: Arc<ChunkIndex>,
    pub overview: Overview,
}

/// What a job of this module sends.
pub enum Arrived {
    Opened(Result<Box<Opened>, Unreadable>),
    /// The span asked for as request `request`; `None` when it could not be read.
    Span {
        request: u64,
        span: Option<Box<Track>>,
    },
}

/// Whether the clip whose video is `video` has an input track beside it.
pub fn has_track(video: &Path) -> bool {
    input_path(video).is_file()
}

fn reader(video: &Path) -> io::Result<BufReader<File>> {
    File::open(input_path(video)).map(BufReader::new)
}

/// Track time in milliseconds of the video time `at` behind a lead of `lead_ms`.
pub fn track_ms(at: TimeSpan, lead_ms: u32) -> u32 {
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
        let opened = read_open(&video, duration).map(Box::new).map_err(|error| {
            tracing::warn!(%error, "editor: the clip's input track was not opened");
            Unreadable::of(&error)
        });
        // The editor is gone when nobody listens.
        let _editor_gone = done.send(Done::Input { id, arrived: Arrived::Opened(opened) });
    });
}

fn read_open(video: &Path, duration: TimeSpan) -> Result<Opened, ReadError> {
    let mut src = reader(video)?;
    let index = ChunkIndex::scan(&mut src)?;
    let lead_ms = index.header().lead_ms;
    let span_ms = (lead_ms, track_ms(duration, lead_ms));
    let overview = Overview::scan(&index, &mut src, span_ms, LANE_STEPS)?;
    Ok(Opened { index: Arc::new(index), overview })
}

/// The read of the span `range` of clip `id`, as request `request`.
struct SpanJob {
    id: ClipId,
    video: PathBuf,
    index: Arc<ChunkIndex>,
    range: (u32, u32),
    request: u64,
}

fn load(job: SpanJob, (spawner, done): (&Spawner, &Sender<Done>)) {
    let done = done.clone();
    spawner.spawn(move || {
        let SpanJob { id, video, index, range, request } = job;
        let mut span = Box::new(Track::default());
        let loaded = reader(&video)
            .map_err(ReadError::Io)
            .and_then(|mut src| index.load(&mut src, range.0, range.1, &mut span));
        let span = match loaded {
            Ok(()) => Some(span),
            Err(error) => {
                tracing::warn!(%error, "editor: a span of the clip's input track was not read");
                None
            }
        };
        // The editor is gone when nobody listens.
        let _editor_gone = done.send(Done::Input { id, arrived: Arrived::Span { request, span } });
    });
}

/// A readable track as the stage holds it.
pub struct Ready {
    index: Arc<ChunkIndex>,
    pub overview: Overview,
    /// The track time of the video's first frame.
    pub lead_ms: u32,
    /// The loaded span; empty before the first one arrives.
    span: Track,
    /// Counts the spans that arrived: what is drawn from one is drawn again from the next.
    pub spans: u64,
}

impl Ready {
    /// The track as the overlay's parts are drawn from it.
    pub fn source(&self) -> Source<'_> {
        Source { overview: &self.overview, span: &self.span, spans: self.spans }
    }

    /// The loaded span when it holds what the pad at `at_ms` of track time is drawn from.
    pub fn span_at(&self, at_ms: u32) -> Option<&Track> {
        self.source().span_at(at_ms)
    }

    /// The span to load for the playhead at `at_ms`.
    fn range_at(&self, at_ms: u32) -> (u32, u32) {
        let end = self.index.end_ms();
        if end <= WHOLE_MS {
            (0, end.max(1))
        } else {
            (at_ms.saturating_sub(BEHIND_MS), at_ms.saturating_add(AHEAD_MS))
        }
    }

    /// Whether the span runs out soon after `at_ms` though the track goes on.
    fn runs_out(&self, at_ms: u32) -> bool {
        let end = self.span.end_ms;
        at_ms.saturating_add(REFILL_MS) >= end && end < self.index.end_ms()
    }
}

#[cfg(test)]
impl Ready {
    /// The whole track in `bytes` beside a video `duration` long.
    pub fn of_bytes(bytes: &[u8], duration: TimeSpan) -> Self {
        let mut src = io::Cursor::new(bytes);
        let index = ChunkIndex::scan(&mut src).unwrap();
        let lead_ms = index.header().lead_ms;
        let span_ms = (lead_ms, track_ms(duration, lead_ms));
        let overview = Overview::scan(&index, &mut src, span_ms, LANE_STEPS).unwrap();
        let mut span = Track::default();
        index.load(&mut src, 0, index.end_ms(), &mut span).unwrap();
        Self { index: Arc::new(index), overview, lead_ms, span, spans: 1 }
    }
}

/// Where the open clip's track stands.
pub enum State {
    Loading,
    Ready(Box<Ready>),
    Unreadable(Unreadable),
}

/// The open clip's input track (module doc).
pub struct Layer {
    pub state: State,
    /// The newest span request, and its range while it runs.
    request: u64,
    asked: Option<(u32, u32)>,
}

impl Layer {
    /// The track of clip `id` beside `video`, being opened.
    pub fn open(
        id: ClipId,
        video: &Path,
        duration: TimeSpan,
        jobs: (&Spawner, &Sender<Done>),
    ) -> Self {
        open(id, video, duration, jobs);
        Self { state: State::Loading, request: 0, asked: None }
    }

    pub fn ready(&self) -> Option<&Ready> {
        match &self.state {
            State::Ready(ready) => Some(ready),
            State::Loading | State::Unreadable(_) => None,
        }
    }

    /// Asks for the span around `at_ms` of track time unless the loaded one or the one on its
    /// way serves it (module doc, Spans).
    pub fn want(
        &mut self,
        at_ms: u32,
        (id, video): (ClipId, &Path),
        jobs: (&Spawner, &Sender<Done>),
    ) {
        let State::Ready(ready) = &self.state else { return };
        let is_served = ready.span_at(at_ms).is_some() && !ready.runs_out(at_ms);
        let range = ready.range_at(at_ms);
        let from = at_ms.saturating_sub(HISTORY_MS);
        let is_coming = self.asked.is_some_and(|(start, end)| start <= from && at_ms < end);
        if is_served || is_coming {
            return;
        }
        self.request += 1;
        self.asked = Some(range);
        let index = Arc::clone(&ready.index);
        let job = SpanJob { id, video: video.to_path_buf(), index, range, request: self.request };
        load(job, jobs);
    }

    /// Takes what a job sent; an outdated span is dropped.
    pub fn arrived(&mut self, arrived: Arrived) {
        match arrived {
            Arrived::Opened(Ok(opened)) => {
                let Opened { index, overview } = *opened;
                let lead_ms = index.header().lead_ms;
                let span = Track::default();
                self.state =
                    State::Ready(Box::new(Ready { index, overview, lead_ms, span, spans: 0 }));
            }
            Arrived::Opened(Err(reason)) => self.state = State::Unreadable(reason),
            Arrived::Span { request, span } if request == self.request => {
                self.asked = None;
                match (&mut self.state, span) {
                    (State::Ready(ready), Some(span)) => {
                        ready.span = *span;
                        ready.spans += 1;
                    }
                    // A track that stopped reading shows no pad from here on.
                    (_, None) => self.state = State::Unreadable(Unreadable::Damaged),
                    (State::Loading | State::Unreadable(_), Some(_)) => {}
                }
            }
            Arrived::Span { .. } => {}
        }
    }
}

/// Writes the part of the track beside `source` that belongs to the cut of `duration` from
/// `in_at` beside the new video `dst` (module doc, The saves). A clip without a track has
/// nothing to carry. A failure leaves no file beside `dst`.
pub fn cut_beside(
    source: &Path,
    dst: &Path,
    in_at: TimeSpan,
    duration: TimeSpan,
) -> Result<(), ReadError> {
    let mut src = match reader(source) {
        Ok(src) => src,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(ReadError::Io(error)),
    };
    let path = input_path(dst);
    let written = File::create(&path)
        .map_err(ReadError::Io)
        .and_then(|file| file::cut(&mut src, BufWriter::new(file), in_at, in_at + duration))
        .and_then(|mut file| file.flush().map_err(ReadError::Io));
    if written.is_err() {
        remove(&path);
    }
    written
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
pub fn cut_sentence(error: &ReadError) -> String {
    tracing::warn!(%error, "editor: the clip's input track was not cut");
    match Unreadable::of(error) {
        Unreadable::Newer => "This clip's input data was made by a newer version of Backspin, \
                              which this version cannot cut. Update Backspin and try again."
            .to_owned(),
        Unreadable::Damaged => "The clip's input data could not be cut along with the video. \
                                Check the drive and try again."
            .to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use bsp_media::test_support::TempDir;

    use super::*;

    #[test]
    fn a_span_serves_the_times_whose_history_it_holds() {
        let ready = Ready::of_bytes(&bsp_input::synthetic::file(13, 3), TimeSpan::from_secs(8));
        assert_eq!(ready.lead_ms, file::LEAD_MS);
        assert_eq!(ready.overview.speed.len(), LANE_STEPS);
        assert!(ready.overview.has_mouse && ready.overview.speed.iter().any(|moved| *moved > 0));
        assert!(ready.span_at(0).is_some() && ready.span_at(12_000).is_some(), "loaded whole");
        assert!(ready.span_at(ready.index.end_ms()).is_none(), "nothing past the track");
        assert_eq!(ready.range_at(9_000), (0, ready.index.end_ms()), "a short track is one span");
        assert!(!ready.runs_out(12_900), "and never runs out");
    }

    #[test]
    fn a_save_carries_the_cut_track_and_a_clip_without_one_carries_nothing() {
        let dir = TempDir::new("input-cut-beside");
        let (source, dst) = (dir.path().join("clip.mp4"), dir.path().join("clip (2).mp4"));
        let (from, length) = (TimeSpan::from_secs(2), TimeSpan::from_secs(3));
        cut_beside(&source, &dst, from, length).unwrap();
        assert!(!has_track(&dst), "no track, nothing carried");

        let whole = bsp_input::synthetic::file(13, 3);
        fs::write(input_path(&source), &whole).unwrap();
        assert!(has_track(&source));
        cut_beside(&source, &dst, from, length).unwrap();
        let cut = fs::read(input_path(&dst)).unwrap();
        assert!(cut.len() < whole.len(), "the cut is shorter");
        let ready = Ready::of_bytes(&cut, length);
        assert_eq!(ready.lead_ms, file::LEAD_MS, "its own lead before its first frame");
        assert!(ready.index.end_ms() <= file::LEAD_MS + 3_000 + file::MAX_CHUNK_MS + 1);

        fs::write(input_path(&source), b"not a track").unwrap();
        let error = cut_beside(&source, &dst, from, length).unwrap_err();
        assert!(!has_track(&dst), "a failure leaves no file: {error}");
        assert!(cut_sentence(&error).contains("could not be cut"));
    }
}
