//! The decode thread's sound side: an AAC decoder and a ring per mixed track, the device stream
//! and the adaptive headroom (US-08).
//!
//! - **Which tracks mix** ([`mix_slots`]): the file's audio tracks in order, up to the mixer's
//!   three, at the first track's sample rate. The device stream opens at that rate and Windows
//!   converts it to the device's (`audio::device`), so the player needs no resampler; a track at
//!   another rate (never written by the recorder) is listed but not played.
//! - **Segments.** Every play starts a segment at the play position (`audio::shared`): each track
//!   plans its packets (`seek::plan_audio`), the thread marks the frames written so far as stale,
//!   and writes nothing until the callback has dropped them. So a step, a seek or a resume is
//!   always heard from exactly where the picture stands.
//! - **Refill.** Each round decodes packets until every ring holds the headroom target. The output
//!   wakes the thread for it: once it took on the segment, after each 20 ms of sound it played and
//!   when a ring ran short (`audio::mixer`, The decode thread's wake). A packet's
//!   output first drops what lies before the segment's start (the pre-roll packet whole, then
//!   `skip` frames), and output stops at the presented end (`track::keep`). A gap between two packets
//!   becomes silence and an overlap is dropped, so every track stays on the clip's timeline. Mono
//!   plays on both sides; more than two channels play their first two.
//! - **The device** opens at the first play, not at open: a clip only looked at never wakes the
//!   audio device. A failed open leaves the sound off until the next play tries again; the UI then
//!   runs on the wall clock. A lost stream is reopened on the current default device. Once a pause
//!   has faded out, the stream rests until sound is asked for again (`audio::device`, Rest); a play
//!   that waits for its picture asks for it (`audio::shared`, Hold). Whether it runs is settled
//!   from what is asked, at every play and in every round ([`SoundPart::settle`]), so no order of the
//!   two threads leaves it standing under a play.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::Thread;

use bsp_media::{AudioDecoder, AudioSpec, Mp4File};
use bsp_model::time::{Clock, HNS_PER_SEC, TimeSpan};
use rtrb::RingBuffer;

use super::track::TrackDecode;

use super::Sound;
use crate::audio::device::{self, FeedLease, OutputStream};
use crate::audio::headroom::{CAP, Headroom, LOW_WATER};
use crate::audio::mixer::MixFeed;
use crate::audio::shared::{Device, MAX_TRACKS, Shared};
use crate::clock::AudioReading;
use crate::seek::{Timing, plan_audio};

/// The output rate and, per audio track in file order, its file index and mixer slot.
pub(super) fn mix_slots(file: &Mp4File) -> (u32, Vec<(usize, Option<usize>)>) {
    let rate_of = |track: usize| {
        file.track(track).and_then(|track| track.spec.as_audio()).map(AudioSpec::sample_rate)
    };
    let tracks: Vec<usize> = file.audio_tracks().collect();
    let rate = tracks.first().and_then(|&track| rate_of(track)).unwrap_or(0);
    let mut next = 0;
    let slots = tracks
        .into_iter()
        .map(|track| {
            let slot = (rate > 0 && rate_of(track) == Some(rate) && next < MAX_TRACKS).then(|| {
                next += 1;
                next - 1
            });
            (track, slot)
        })
        .collect();
    (rate, slots)
}

/// `span` as frames at `rate`.
fn frames_in(span: TimeSpan, rate: u32) -> usize {
    let hns = u128::try_from(span.as_hns()).unwrap_or(0);
    let frames = hns * u128::from(rate) / u128::from(HNS_PER_SEC.unsigned_abs());
    usize::try_from(frames).unwrap_or(usize::MAX)
}

/// A segment the thread started and whether the callback took it on.
#[derive(Clone, Copy, Debug)]
struct Segment {
    epoch: u64,
    acked: bool,
    /// The player knows that its clock goes on without this sound.
    is_over: bool,
}

pub(super) struct SoundPart {
    shared: Arc<Shared>,
    tracks: Vec<TrackDecode>,
    clock: Arc<dyn Clock>,
    /// The feed while no stream holds it: before the first open.
    feed: Option<MixFeed>,
    /// Where a dropped stream's lease sends the feed back.
    home: Receiver<MixFeed>,
    home_sender: Sender<MixFeed>,
    stream: Option<OutputStream>,
    /// The stream was stopped for a pause.
    is_resting: bool,
    /// Where the mix plays: the device, or the tests' null output.
    output: Sound,
    headroom: Headroom,
    segment: Option<Segment>,
    starved: u64,
    /// The decode thread, unparked by the output and the stream's error handler.
    thread: Thread,
}

impl SoundPart {
    /// `None` when the clip has no track to mix; `output` says where the mix plays.
    pub(super) fn new(
        file: &Mp4File,
        output: Sound,
        clock: Arc<dyn Clock>,
        thread: Thread,
    ) -> Option<Self> {
        let (rate, slots) = mix_slots(file);
        let ring = frames_in(CAP, rate) * 2;
        let mut tracks = Vec::with_capacity(MAX_TRACKS);
        let mut consumers = Vec::with_capacity(MAX_TRACKS);
        for (track, slot) in slots {
            let Some((slot, source)) = slot.zip(file.track(track)) else {
                continue;
            };
            let Some(spec) = source.spec.as_audio() else {
                continue;
            };
            let decoder = AudioDecoder::new(spec)
                .inspect_err(|error| tracing::warn!(%error, track, "player: audio track silent"))
                .ok();
            let (producer, consumer) = RingBuffer::new(ring);
            consumers.push(consumer);
            let timing = (rate, source.timescale());
            tracks.push(TrackDecode::new((track, slot), decoder, timing, producer));
        }
        if tracks.is_empty() {
            return None;
        }
        let shared = Arc::new(Shared::new(rate));
        let feed = MixFeed::new(consumers, Arc::clone(&shared), Arc::clone(&clock));
        let (home_sender, home) = mpsc::channel();
        Some(Self {
            shared,
            tracks,
            clock,
            feed: Some(feed),
            home,
            home_sender,
            stream: None,
            is_resting: false,
            output,
            headroom: Headroom::default(),
            segment: None,
            starved: 0,
            thread,
        })
    }

    pub(super) fn shared(&self) -> Arc<Shared> {
        Arc::clone(&self.shared)
    }

    /// Tells the file that each track's first packet is read soon (a play from the start).
    pub(super) fn will_start(&self, file: &Mp4File) {
        for track in &self.tracks {
            file.will_read(track.track(), 0);
        }
    }

    /// Why the clip fails, once a track's packet did not read (`video`, Errors).
    pub(super) fn lost(&self) -> Option<crate::state::FailReason> {
        self.tracks.iter().find_map(TrackDecode::lost)
    }

    /// Starts segment `epoch` at `at` (module doc).
    pub(super) fn play(&mut self, file: &Mp4File, at: TimeSpan, epoch: u64) {
        if self.shared.device() == Device::Live {
            self.settle();
        } else {
            self.open();
        }
        let mut written = [0; MAX_TRACKS];
        let mut finished = [true; MAX_TRACKS];
        for track in &mut self.tracks {
            if let Some(source) = file.track(track.track()) {
                track.start(source, plan_audio(&Timing::of(source), at));
            }
            if let Some(packet) = track.next_packet() {
                file.will_read(track.track(), packet);
            }
            if let (Some(mark), Some(ended)) =
                (written.get_mut(track.slot()), finished.get_mut(track.slot()))
            {
                *mark = track.written();
                *ended = track.done();
            }
        }
        let count = self.tracks.len();
        let (written, finished) = (written.get(..count), finished.get(..count));
        self.shared.begin_segment(
            epoch,
            at,
            written.unwrap_or_default(),
            finished.unwrap_or_default(),
        );
        self.segment = Some(Segment { epoch, acked: false, is_over: false });
        self.starved = self.shared.starved();
    }

    /// Reopens a lost stream, lets one rest that nobody hears and tops up the rings; the output
    /// wakes the thread for the next round (module doc, Refill). Whether the sound of this segment no
    /// longer leads the clock from now on: it played out, or its device failed.
    pub(super) fn service(&mut self, file: &Mp4File) -> bool {
        self.refill(file);
        let is_failed = self.shared.device() == Device::Failed;
        let Some(segment) = self.segment.as_mut().filter(|segment| !segment.is_over) else {
            return false;
        };
        let has_ended = |reading: AudioReading| reading.drained && reading.epoch == segment.epoch;
        segment.is_over = is_failed || self.shared.reading().is_some_and(has_ended);
        segment.is_over
    }

    fn refill(&mut self, file: &Mp4File) {
        if self.shared.take_lost() {
            self.replace_stream();
        }
        self.settle();
        if self.shared.device() != Device::Live {
            return;
        }
        let Some(segment) = &mut self.segment else { return };
        if !segment.acked {
            if !self.shared.is_acked(segment.epoch) {
                return;
            }
            segment.acked = true;
        }
        let playing = self.shared.playing();
        self.watch_load(playing);
        let target = frames_in(self.headroom.target(), self.shared.rate());
        for track in &mut self.tracks {
            track.fill(file, target, &self.shared);
        }
    }

    /// Stops the stream once nobody hears it and starts it as soon as sound is asked for (module
    /// doc, The device).
    fn settle(&mut self) {
        let rests = self.shared.may_rest();
        let Some(stream) = self.stream.as_ref().filter(|_| rests != self.is_resting) else {
            return;
        };
        match if rests { stream.rest() } else { stream.wake() } {
            Ok(()) => self.is_resting = rests,
            Err(error) => {
                tracing::warn!(%error, "player: the audio output is gone");
                self.replace_stream();
            }
        }
    }

    /// Drops a lost stream, which sends the feed home through its lease, and opens the next one if
    /// sound is asked for; otherwise the next play does.
    fn replace_stream(&mut self) {
        self.stream = None;
        self.is_resting = false;
        self.shared.set_device(Device::Closed);
        if !self.shared.paused() {
            self.open();
        }
    }

    /// Feeds the headroom its signs of load (`audio::headroom`).
    fn watch_load(&mut self, playing: bool) {
        let starved = self.shared.starved();
        let decoding = self.tracks.iter().any(|track| !track.done());
        let underrun = playing && decoding && starved > self.starved;
        self.starved = starved;
        let low = frames_in(LOW_WATER, self.shared.rate());
        let late = playing && self.tracks.iter().any(|track| track.ran_low(low));
        if let Some(target) = self.headroom.observe(underrun || late, self.clock.now()) {
            tracing::debug!(
                target_ms = target.as_millis(),
                underrun,
                late,
                "player: audio headroom"
            );
        }
    }

    fn open(&mut self) {
        let Some(feed) = self.feed.take().or_else(|| self.home.try_recv().ok()) else {
            self.shared.set_device(Device::Failed);
            return;
        };
        let lease = FeedLease::new(feed, self.home_sender.clone(), self.thread.clone());
        let (shared, thread) = (Arc::clone(&self.shared), self.thread.clone());
        let lost = move || {
            shared.report_lost();
            thread.unpark();
        };
        let opened = match self.output {
            #[cfg(feature = "test-support")]
            Sound::Null => device::open_null(
                lease,
                self.shared.rate(),
                Arc::clone(&self.clock),
                Arc::clone(&self.shared),
            ),
            Sound::Device | Sound::Off => device::open(lease, self.shared.rate(), lost),
        };
        match opened {
            Ok(stream) => {
                self.stream = Some(stream);
                self.shared.set_device(Device::Live);
            }
            Err(error) => {
                tracing::warn!(%error, "player: no audio output; the clip plays without sound");
                self.shared.set_device(Device::Failed);
            }
        }
    }
}

#[cfg(test)]
#[path = "sound_tests.rs"]
mod tests;
