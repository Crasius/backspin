//! Long recordings (`docs/product.md`, Recordings; PL-08): the feeds from the video and audio
//! threads ([`feed`]), the writer thread ([`writer`]), the input track it writes beside the file
//! ([`input`]) and the state file that makes a crash recoverable ([`state`]).
//!
//! A [`RecordingRun`] is started by the control thread: it creates the feeds, starts the writer
//! and hands the producers back for the encoder and audio threads. Stopping is the producers'
//! end: the control thread tells both threads that the recording ends, each drops its feeds behind
//! what it was handed until then (`crate::ring::order`), the writer reads what is left,
//! finishes and reports through the callback, and the control thread joins it when the report
//! arrives. A writer that panics reports a failed recording, so whoever waits for the report
//! gets one. What the game said before the stop may reach the control thread after it
//! (`crate::control::late`): until then the control thread keeps the marks open
//! ([`RecordingRun::keep_open`]), and the writer, whose file is finished by then, waits with the
//! sidecar. Events during the recording go to [`RecordingRun::mark`], the game's round states
//! to [`RecordingRun::mark_round`] (only a change) and the start of each match with its facets to
//! [`RecordingRun::mark_match`] (the recording's course; `bsp_model::clip::course`): at
//! most [`MAX_MARKERS`] of each, later ones are dropped and logged. The facets the file is filed
//! under are the ones in the writer's slot when it finishes: those at the start, replaced by every
//! later stretch the control thread tells ([`RecordingRun::set_facets`]; `crate::clips::facets`, A
//! recording's facets). Neither lock is taken by a pipeline thread: the control thread writes,
//! the writer thread reads once, at the file's end. A rate control that changes while it runs
//! (`control::live`, Live changes) is told to [`RecordingRun::rate_changed`], so the sidecar
//! names the file's measured bitrate, not the one of its start.

pub(crate) mod feed;
pub(crate) mod input;
pub(crate) mod state;
pub(crate) mod writer;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle, Thread};

use bsp_i18n::t;
use bsp_model::clip::{AudioTrackKind, Facet};
use bsp_model::event::{Event, RoundState};
use bsp_model::game::GameId;
use bsp_model::time::Timestamp;

use crate::clips::known::Ext;
use crate::clips::window::Label;
use crate::recording::feed::{FeedConsumer, FeedProducer};
use crate::recording::writer::{RecordingOutcome, WriterParts};

pub(crate) const MAX_MARKERS: usize = 4096;

/// What the control thread logs for a recording while it runs (module doc); the writer reads
/// it once, at the file's end.
#[derive(Debug, Default)]
pub(crate) struct Marks {
    pub(crate) events: Vec<Event>,
    pub(crate) labels: Vec<Label>,
    pub(crate) rounds: Vec<(Timestamp, RoundState)>,
    pub(crate) matches: Vec<(Timestamp, Vec<Facet>)>,
    /// Something of before the stop may still come ([`OpenMarks`]).
    is_open: bool,
}

/// What is said of a recording may still change, so its writer waits with the sidecar, until this
/// is dropped (module doc).
pub(crate) struct OpenMarks {
    markers: Arc<Mutex<Marks>>,
    writer: Option<Thread>,
}

impl Drop for OpenMarks {
    fn drop(&mut self) {
        self.markers.lock().unwrap_or_else(PoisonError::into_inner).is_open = false;
        if let Some(writer) = &self.writer {
            writer.unpark();
        }
    }
}

/// Takes the marks once nothing more comes (module doc); on the writer thread.
fn take_closed(markers: &Mutex<Marks>) -> Marks {
    loop {
        {
            let mut marks = markers.lock().unwrap_or_else(PoisonError::into_inner);
            if !marks.is_open {
                return std::mem::take(&mut *marks);
            }
        }
        thread::park();
    }
}

/// Appends `item` to `list` while it holds fewer than [`MAX_MARKERS`] (module doc).
fn bounded<T>(list: &mut Vec<T>, item: T, what: &str) {
    if list.len() < MAX_MARKERS {
        list.push(item);
    } else {
        tracing::warn!("the recording holds {MAX_MARKERS} {what}; later ones are not kept");
    }
}

/// A running recording (module doc).
pub(crate) struct RecordingRun {
    game: GameId,
    markers: Arc<Mutex<Marks>>,
    rate_changed: Arc<AtomicBool>,
    facets: Arc<Mutex<Vec<Facet>>>,
    known: Arc<Mutex<Ext>>,
    thread: Option<JoinHandle<()>>,
}

/// A recording's feeds of the sound, one per kind of track, whether the session has it or not.
pub(crate) type AudioFeeds = Vec<(AudioTrackKind, FeedProducer)>;

/// The producers the encoder and audio threads write into.
pub(crate) struct Feeds {
    pub(crate) video: FeedProducer,
    pub(crate) audio: AudioFeeds,
}

impl RecordingRun {
    /// Starts the writer on feeds of the given sizes, the audio's for each track; `build`
    /// completes its parts with the consumers and the marker log, `report` gets the outcome on the
    /// writer thread.
    pub(crate) fn start(
        video_feed_bytes: usize,
        audio_feed_bytes: usize,
        build: impl FnOnce(FeedConsumer, Vec<FeedConsumer>, Arc<Mutex<Marks>>) -> WriterParts,
        report: impl FnOnce(RecordingOutcome) + Send + 'static,
    ) -> Result<(Self, Feeds), String> {
        let (mut video, video_out) = feed::feed(video_feed_bytes);
        let (mut audio, audio_out): (AudioFeeds, _) = AudioTrackKind::ALL
            .into_iter()
            .map(|kind| {
                let (producer, consumer) = feed::feed(audio_feed_bytes);
                ((kind, producer), consumer)
            })
            .unzip();
        let markers = Arc::new(Mutex::new(Marks::default()));
        let parts = build(video_out, audio_out, Arc::clone(&markers));
        let game = parts.draft.game.clone();
        let facets = Arc::clone(&parts.facets);
        let known = Arc::clone(&parts.known);
        let rate_changed = Arc::clone(&parts.rate_changed);
        let thread = thread::Builder::new()
            .name("bsp-engine recording".to_owned())
            .spawn(move || {
                // The parts are gone after a panic, so nothing sees them half changed.
                let outcome = catch_unwind(AssertUnwindSafe(|| writer::run(parts)));
                report(outcome.unwrap_or_else(|_| RecordingOutcome {
                    entry: Err(t!("recording.writer_failed").to_owned()),
                    cut_short: None,
                }));
            })
            .map_err(|e| t!("recording.writer_thread", error = e.to_string()))?;
        video.wakes(thread.thread().clone());
        for (_, audio) in &mut audio {
            audio.wakes(thread.thread().clone());
        }
        let run = Self { game, markers, facets, known, rate_changed, thread: Some(thread) };
        Ok((run, Feeds { video, audio }))
    }

    /// The game it records.
    pub(crate) const fn game(&self) -> &GameId {
        &self.game
    }

    /// The encoder's rate control changed while the recording runs (module doc).
    pub(crate) fn rate_changed(&self) {
        self.rate_changed.store(true, Ordering::Relaxed);
    }

    /// Keeps the marks open past the recording's end (module doc); called before its feeds end.
    pub(crate) fn keep_open(&self) -> OpenMarks {
        self.marks().is_open = true;
        let writer = self.thread.as_ref().map(|thread| thread.thread().clone());
        OpenMarks { markers: Arc::clone(&self.markers), writer }
    }

    /// Files the recording under `facets` from now on (module doc).
    pub(crate) fn set_facets(&self, facets: &[Facet]) {
        let mut slot = self.facets.lock().unwrap_or_else(PoisonError::into_inner);
        slot.clear();
        slot.extend_from_slice(facets);
    }

    /// What add-ons know of the recording from now on: its file says what was true last
    /// (`crate::clips::known`).
    pub(crate) fn set_known(&self, known: Ext) {
        *self.known.lock().unwrap_or_else(PoisonError::into_inner) = known;
    }

    /// What add-ons know of it now.
    #[cfg(test)]
    pub(crate) fn known(&self) -> Ext {
        self.known.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The facets the recording is filed under now.
    #[cfg(test)]
    pub(crate) fn facets(&self) -> Vec<Facet> {
        self.facets.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The events marked so far.
    #[cfg(test)]
    pub(crate) fn markers(&self) -> Vec<Event> {
        self.marks().events.clone()
    }

    /// The round states logged so far.
    #[cfg(test)]
    pub(crate) fn rounds(&self) -> Vec<(Timestamp, RoundState)> {
        self.marks().rounds.clone()
    }

    /// The matches logged so far.
    #[cfg(test)]
    pub(crate) fn matches(&self) -> Vec<(Timestamp, Vec<Facet>)> {
        self.marks().matches.clone()
    }

    fn marks(&self) -> std::sync::MutexGuard<'_, Marks> {
        self.markers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Logs an event for the recording's markers.
    pub(crate) fn mark(&self, event: Event) {
        bounded(&mut self.marks().events, event, "markers");
    }

    /// Logs the words of the bookmark at `at`.
    pub(crate) fn label(&self, at: Timestamp, label: String) {
        bounded(&mut self.marks().labels, (at, label), "labels");
    }

    /// Logs the game's round state at `at` when it changed (module doc).
    pub(crate) fn mark_round(&self, state: RoundState, at: Timestamp) {
        let rounds = &mut self.marks().rounds;
        if rounds.last().map(|(_, last)| *last) != Some(state) {
            bounded(rounds, (at, state), "round states");
        }
    }

    /// Logs the start of a match at `at` with its `facets` (module doc).
    pub(crate) fn mark_match(&self, facets: &[Facet], at: Timestamp) {
        bounded(&mut self.marks().matches, (at, facets.to_vec()), "matches");
    }

    /// Waits for the writer thread, which has reported (or is about to).
    pub(crate) fn join(mut self) {
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the recording writer thread panicked");
        }
    }
}
