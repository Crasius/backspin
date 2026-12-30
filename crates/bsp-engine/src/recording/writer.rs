//! The recording writer thread (crate doc, Threads): the feeds into a `FragmentWriter`
//! (`Durability::ProcessCrash`, PL-08), the state file while it runs, and the sidecar at the
//! end. The recorder writes no picture of a recording or a clip: it decodes no video, and the
//! app makes a clip's picture on the GPU at the card's first view.
//!
//! - **Start.** The first video record is the keyframe the encoder forced when the feed was
//!   installed (the route skips delta frames before it). Its pts is the file's origin; the
//!   session's specs at that moment are the file's tracks; the file is named like a clip.
//! - **The clips folder only.** A clip whose clips folder cannot be made goes to the fallback
//!   folder (`bsp_store::AppPaths`, The fallback folder); a recording does not. It may run
//!   for hours, the fallback folder sits on the system drive, and the free-space check watches
//!   only the clips folder's drive (`control::ticks`), so nothing would warn before Windows runs
//!   out of room. The recording fails at its start instead, and the failure names the folder and
//!   why it cannot be written; the user sees it at once and can start again.
//! - **Loop.** Everything the feeds hold, always the oldest of the records at their fronts, then it
//!   parks until a feed's producer wakes it: at each video keyframe, which closes the fragment
//!   before it, and for a feed that fills, an overflow, a cut or the producer's end
//!   (`recording::feed`, Wake). By time and not feed by feed: a keyframe waits behind a second of
//!   video by then, and with the video first it would close the fragment before that second's sound
//!   is in it; the first fragment also fixes the start of every track that is in it
//!   (`bsp_media::write`, Init timing). Each sound track has a feed of its own, because their
//!   packets come out of step: in one feed, a track's later packet would hide another's earlier
//!   one behind it. Audio before the origin and samples whose pts does not rise are dropped.
//! - **End.** Both producers gone (the recording stopped or the session ended), a feed that
//!   overflowed, a video feed its producer cut (`recording::feed`, End), or a write error. After a
//!   cut each sound track is taken up to the last video frame and the rest dropped, so the file does
//!   not go on without a picture (audio written before the cut showed may pass that frame by the
//!   video's latency behind the audio, tens of milliseconds). A sound encoder hands a chunk out 43 ms
//!   after it took it, so a track may still owe sound of before that frame: the file stays open until
//!   each has passed it or is over. The control thread is told ([`WriterParts::pictures_ended`]) and
//!   has every track end there (`crate::audio`, Boundaries), one that brings nothing any more after a
//!   second. The writer finishes the file, waits
//!   while its marks are open (`crate::recording`), then writes the sidecar; if finishing fails,
//!   the sidecar comes from the file's own content as in crash recovery (`recording::state`).
//!   Markers are the events the control thread logged during the recording, its course the round
//!   states and matches it logged ([`keep_course`]), and the facets are the ones its slot
//!   holds then (`crate::recording`); a recording recovered after a crash keeps those of its
//!   start, which the state file's draft holds. The sidecar's bitrate is the
//!   draft's, or the file's own average when the draft has none or the rate control changed
//!   while the recording ran ([`WriterParts::rate_changed`]).
//! - **Input.** A recording of a session that records input ([`WriterParts::input`]) gets its
//!   companion `<stem>.bspinput`: made with the file, appended to at each video keyframe and
//!   finished with the video's end, before the sidecar ([`super::input`]).
//! - **Priority.** The file is written at normal priority, through the system cache: each
//!   fragment is handed to Windows as it closes (PL-08). In background mode (`crate::clips::disk`,
//!   Priority) the video feed's deepest fill reached 12.1 to 15.4 MB of its 50 MB within 20 s at
//!   100 Mbit/s next to a reader that never lets the drive idle, against 0.6 MB at normal priority
//!   while that reader kept 99 % of its throughput and its p99 read time, and nothing shows that it
//!   stays bounded for longer; the feed's end is the recording's end (`recording::feed`). Once the
//!   file is finished, the thread enters background mode for the sidecar.

use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use bsp_i18n::{Text, t, text};
use bsp_input::LogReader;
use bsp_media::{Durability, FragmentWriter, Sample, TrackSpec};
use bsp_model::clip::course::{self, MatchMark, RoundMark};
use bsp_model::clip::{Facet, Sidecar};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{self, ClipEntry};

use crate::clips::known::Ext;
use crate::clips::platform;
use crate::clips::sidecar::{self, Draft, Written};
use crate::clips::timeline::{SessionSpecs, TrackTimeline, Tracks, sample_duration};
use crate::clips::window::markers;
use crate::recording::feed::{FeedConsumer, Record, Stream};
use crate::recording::input::InputFile;
use crate::recording::state::{self, RecordingState};
use crate::recording::{Marks, take_closed};

/// How a recording ended.
#[derive(Debug)]
pub(crate) struct RecordingOutcome {
    /// The finished file, or why there is none.
    pub(crate) entry: Result<ClipEntry, String>,
    /// Why the recording ended before it was stopped: the disk did not keep up, or a write
    /// failed.
    pub(crate) cut_short: Option<String>,
}

/// The reason given when a feed overflowed.
pub(crate) const DISK_BEHIND: Text = text!("recording.disk_behind");

pub(crate) struct WriterParts {
    pub(crate) video: FeedConsumer,
    /// The sound tracks' feeds (module doc, Loop).
    pub(crate) audio: Vec<FeedConsumer>,
    pub(crate) specs: Arc<SessionSpecs>,
    pub(crate) draft: Draft,
    pub(crate) library: Arc<Catalogue>,
    pub(crate) utc_offset_minutes: i32,
    pub(crate) markers: Arc<Mutex<Marks>>,
    /// Set by the control thread when the encoder's rate control changed while the recording ran.
    pub(crate) rate_changed: Arc<AtomicBool>,
    /// The facets the file is filed under when it finishes (`crate::recording`).
    pub(crate) facets: Arc<Mutex<Vec<Facet>>>,
    /// What add-ons said is true when it finishes (`crate::clips::known`).
    pub(crate) known: Arc<Mutex<Ext>>,
    /// The input log's reader while the session records input (`crate::clips::input`).
    pub(crate) input: Option<LogReader>,
    /// Told when the pictures end before the recording does, with the time of the last one (module
    /// doc, End).
    pub(crate) pictures_ended: Box<dyn Fn(Timestamp) + Send>,
}

/// An open file and the timelines of its tracks.
struct Open {
    writer: FragmentWriter,
    tracks: Tracks,
    specs: Vec<TrackSpec>,
    timelines: Vec<TrackTimeline>,
    origin: bsp_model::time::Timestamp,
    /// The newest video record's pts.
    last_video: bsp_model::time::Timestamp,
    /// [`WriterParts::pictures_ended`] was told.
    is_told: bool,
    sidecar: Sidecar,
    path: std::path::PathBuf,
    /// The file's input track while it is written (module doc, Input).
    input: Option<InputFile>,
}

pub(crate) fn run(mut parts: WriterParts) -> RecordingOutcome {
    // Holds only a record split by a feed's wrap (`recording::feed`, Copies).
    let mut scratch = Vec::new();
    let mut open = match wait_for_keyframe(&mut parts, &mut scratch) {
        Some(Ok(open)) => open,
        Some(Err(error)) => {
            let error = t!("recording.not_started", error);
            return RecordingOutcome { entry: Err(error), cut_short: None };
        }
        None => {
            let error = t!("recording.no_frame").to_owned();
            let cut = parts.video.cut().map(|cut| cut.reason().to_owned());
            let cut_short =
                cut.or_else(|| parts.video.overflowed().then(|| DISK_BEHIND.get().to_owned()));
            return RecordingOutcome { entry: Err(error), cut_short };
        }
    };
    loop {
        // This thread reads no clock, so it checks in to the end-to-end check's CPU meter here.
        #[cfg(test)]
        bsp_testkit::cpu::check_in(None);
        if let ControlFlow::Break(cut_short) = round(&mut open, &mut parts, &mut scratch) {
            return RecordingOutcome { entry: finish(open, &parts), cut_short };
        }
        thread::park();
    }
}

/// One turn of the loop (module doc): writes what the feeds hold. Breaks when the recording ends
/// here, with why it ends early if it does.
fn round(
    open: &mut Open,
    parts: &mut WriterParts,
    scratch: &mut Vec<u8>,
) -> ControlFlow<Option<String>> {
    // Read before the records: every one of a cut feed was pushed before its cut.
    let cut = parts.video.cut();
    let written = write_waiting(open, parts, scratch);
    if let Some(cut) = cut {
        return match written.and_then(|()| audio_to_video_end(open, &mut parts.audio, scratch)) {
            Err(failure) => ControlFlow::Break(Some(failure)),
            Ok(true) => ControlFlow::Break(Some(cut.reason().to_owned())),
            // A track's end wakes this thread.
            Ok(false) => {
                if !std::mem::replace(&mut open.is_told, true) {
                    (parts.pictures_ended)(open.last_video);
                }
                ControlFlow::Continue(())
            }
        };
    }
    if let Err(failure) = written {
        return ControlFlow::Break(Some(failure));
    }
    if parts.video.overflowed() || parts.audio.iter().any(FeedConsumer::overflowed) {
        return ControlFlow::Break(Some(DISK_BEHIND.get().to_owned()));
    }
    if parts.video.is_finished() && parts.audio.iter().all(FeedConsumer::is_finished) {
        // The sound of a track whose encoder kept its last chunks.
        let cut = parts.audio.iter().find_map(FeedConsumer::cut);
        return ControlFlow::Break(cut.map(|cut| cut.reason().to_owned()));
    }
    ControlFlow::Continue(())
}

/// The sound feed with the oldest front record, and that record's pts.
fn oldest(audio: &mut [FeedConsumer]) -> Option<(&mut FeedConsumer, Timestamp)> {
    let fronts = audio.iter_mut().filter_map(|feed| feed.next_pts().map(|pts| (feed, pts)));
    fronts.min_by_key(|(_, pts)| *pts)
}

/// Writes the records of all feeds, the oldest first and the video first at the same pts.
fn write_waiting(
    open: &mut Open,
    parts: &mut WriterParts,
    scratch: &mut Vec<u8>,
) -> Result<(), String> {
    loop {
        let feed = match (parts.video.next_pts(), oldest(&mut parts.audio)) {
            (Some(video), Some((sound, at))) if at < video => sound,
            (Some(_), _) => &mut parts.video,
            // A cut seen now stops the audio here; the next round ends the file at the video's end.
            (None, Some((sound, _))) if parts.video.cut().is_none() => sound,
            (None, _) => return Ok(()),
        };
        let Some(pushed) = feed.next(scratch, |record| push(open, record)) else { return Ok(()) };
        pushed?;
    }
}

/// Reads the video feed up to its first keyframe and opens the file there; `None` when the feed
/// ended first.
fn wait_for_keyframe(
    parts: &mut WriterParts,
    scratch: &mut Vec<u8>,
) -> Option<Result<Open, String>> {
    loop {
        let WriterParts { video, specs, draft, library, utc_offset_minutes, input, .. } =
            &mut *parts;
        let opened = video.next(scratch, |record| {
            record.keyframe.then(|| {
                let mut open =
                    open_file(specs, draft, &library.paths(), *utc_offset_minutes, record.pts)?;
                open.input = input.take().and_then(|reader| open_input(reader, &open));
                push(&mut open, record).map(|()| open)
            })
        });
        match opened {
            Some(Some(opened)) => return Some(opened),
            // A delta frame before the first keyframe.
            Some(None) => continue,
            None => {}
        }
        if parts.video.is_finished() || parts.video.overflowed() {
            return None;
        }
        thread::park();
    }
}

fn open_file(
    specs: &SessionSpecs,
    draft: &Draft,
    paths: &AppPaths,
    utc_offset_minutes: i32,
    origin: bsp_model::time::Timestamp,
) -> Result<Open, String> {
    let tracks = specs.tracks().ok_or_else(|| t!("recording.no_header"))?;
    let sidecar = sidecar::draft(draft, &tracks, origin);
    let local = draft.created.with_offset_minutes(utc_offset_minutes);
    // The clips folder only (module doc).
    let name = library::new_clip_path(paths, &sidecar, local).map_err(|error| {
        t!(
            "recording.folder",
            folder = paths.clips_dir().display().to_string(),
            error = error.to_string()
        )
    })?;
    let path = name.video().to_owned();
    let specs = tracks.all();
    let writer =
        FragmentWriter::create(&path, &specs, Durability::ProcessCrash, Some(draft.created))
            .map_err(|e| e.to_string())?;
    // The video lies there from here on, which holds the name.
    drop(name);
    let record = RecordingState { video_path: path.clone(), sidecar: sidecar.clone() };
    if let Err(error) = state::save(paths, &record) {
        tracing::warn!("recording-state.json not written; a crash would leave no sidecar: {error}");
    }
    let timelines = vec![TrackTimeline::new(origin); specs.len()];
    let input = None;
    Ok(Open {
        writer,
        tracks,
        specs,
        timelines,
        origin,
        last_video: origin,
        is_told: false,
        sidecar,
        path,
        input,
    })
}

/// The companion of the file just opened; a failure is logged and the recording has none.
fn open_input(reader: LogReader, open: &Open) -> Option<InputFile> {
    match InputFile::create(reader, &open.path, open.origin) {
        Ok(Some(input)) => Some(input),
        Ok(None) => {
            tracing::info!(
                "the recording gets no input track: the input log began after its first frame"
            );
            None
        }
        Err(error) => {
            tracing::warn!("the recording's input track was not made: {error}");
            None
        }
    }
}

/// The sound the feeds hold up to the last video frame, after the video was cut (module doc,
/// End); what is later is dropped. Whether every track has come that far, or brings nothing more.
fn audio_to_video_end(
    open: &mut Open,
    audio: &mut [FeedConsumer],
    scratch: &mut Vec<u8>,
) -> Result<bool, String> {
    // Read before the records: a feed that is over by then holds its last.
    let is_over: Vec<bool> =
        audio.iter().map(|feed| feed.is_abandoned() || feed.overflowed()).collect();
    while let Some((feed, at)) = oldest(audio)
        && at <= open.last_video
        && let Some(pushed) = feed.next(scratch, |record| push(open, record))
    {
        pushed?;
    }
    Ok(audio.iter_mut().zip(is_over).all(|(feed, is_over)| is_over || feed.next_pts().is_some()))
}

/// Adds one record to the file; records of tracks the file does not hold, audio before the
/// origin and pts that do not rise are skipped.
fn push(open: &mut Open, record: Record<'_>) -> Result<(), String> {
    let index = match record.stream {
        Stream::Video => Some(0),
        Stream::Audio(kind) => open.tracks.audio_index(kind),
    };
    let Some(index) = index else { return Ok(()) };
    if record.pts < open.origin {
        return Ok(());
    }
    if record.stream == Stream::Video {
        open.last_video = record.pts;
    }
    let (Some(spec), Some(timeline)) = (open.specs.get(index), open.timelines.get_mut(index))
    else {
        return Ok(());
    };
    let Some(pts) = timeline.pts(spec, record.pts) else { return Ok(()) };
    let keyframe = record.keyframe || !spec.is_video();
    let sample = Sample { data: record.data, pts, duration: sample_duration(spec), keyframe };
    open.writer.push(index, sample).map_err(|e| e.to_string())?;
    if record.keyframe && record.stream == Stream::Video {
        follow_input(open, record.pts);
    }
    Ok(())
}

/// A fragment of the video began at `video_at`: the input track follows (module doc, Input). A
/// write that fails ends the track, not the recording.
fn follow_input(open: &mut Open, video_at: bsp_model::time::Timestamp) {
    if let Some(input) = open.input.as_mut()
        && let Err(error) = input.follow(video_at)
    {
        tracing::warn!("the recording's input track ends here: {error}");
        open.input = None;
    }
}

fn finish(open: Open, parts: &WriterParts) -> Result<ClipEntry, String> {
    let Open { writer, tracks, mut sidecar, path, origin, last_video, input, .. } = open;
    let finished = writer.finish();
    // The feeds are read to their end: the rest yields to the game (module doc, Priority).
    if let Err(error) = platform::begin_background_mode() {
        tracing::warn!("the recording's sidecar stays at normal priority: {error}");
    }
    // The track ends with the video; a file that did not finish cleanly ends at its last frame.
    let video_end = finished.as_ref().map_or(last_video, |summary| origin + summary.duration);
    if let Some(input) = input
        && let Err(error) = input.finish(video_end)
    {
        tracing::warn!("the recording's input track misses its end: {error}");
    }
    let marks = take_closed(&parts.markers);
    sidecar.facets.clone_from(&parts.facets.lock().unwrap_or_else(PoisonError::into_inner));
    sidecar.ext.clone_from(&parts.known.lock().unwrap_or_else(PoisonError::into_inner));
    let entry = match finished {
        Ok(summary) => {
            let end = origin + summary.duration;
            let written = Written {
                duration: summary.duration,
                bytes: summary.bytes,
                samples: &summary.samples,
            };
            let measured =
                parts.draft.bitrate.is_none() || parts.rate_changed.load(Ordering::Relaxed);
            let marked = markers(&marks.events, origin, end);
            sidecar::mark(&mut sidecar, &parts.draft, &marked, &marks.labels);
            keep_course(&mut sidecar, &marks, origin, summary.duration);
            sidecar::complete(&mut sidecar, &tracks, &written, measured);
            library::write_new(&parts.library, &sidecar, &path).map_err(|e| e.to_string())
        }
        Err(error) => {
            tracing::error!("the recording did not finish cleanly, reading it back: {error}");
            state::finish_from_probe(&parts.library, &path, sidecar)
        }
    };
    parts.library.rest();
    if entry.is_ok()
        && let Err(error) = state::finished(&parts.library.paths(), &path)
    {
        tracing::warn!("recording-state.json not removed: {error}");
    }
    entry
}

/// The recording's course (`bsp_model::clip::course`): the round states and matches the
/// control thread logged, at their offsets from the first frame `origin`, what stood before it
/// at zero.
fn keep_course(sidecar: &mut Sidecar, marks: &Marks, origin: Timestamp, duration: TimeSpan) {
    let at = |time: Timestamp| time.since(origin).max(TimeSpan::ZERO);
    let rounds: Vec<RoundMark> =
        marks.rounds.iter().map(|&(time, state)| RoundMark { at: at(time), state }).collect();
    let matches: Vec<MatchMark> = marks
        .matches
        .iter()
        .map(|(time, facets)| MatchMark { at: at(*time), facets: facets.clone() })
        .collect();
    sidecar.rounds = course::within(&rounds, TimeSpan::ZERO, duration);
    sidecar.matches = course::within(&matches, TimeSpan::ZERO, duration);
}

#[cfg(test)]
#[path = "writer_tests.rs"]
mod tests;
