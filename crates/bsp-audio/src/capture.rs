//! The capture threads: one per track, event-driven, MMCSS, with device-loss restart.
//!
//! - **Thread.** Each [`AudioCapture`] owns one thread in the MTA, registered with MMCSS as an
//!   "Audio" task (the recorder lowers its own process priority; PL-07). It waits on the
//!   stream's buffer event or the stop event with a [`WAKE_MS`] timeout, drains every waiting
//!   packet into its [`TrackAssembler`] and the sink, then lets the timeline fill silence for a
//!   source that delivered nothing. It never sleeps, locks or allocates in steady state
//!   (PL-01, PL-03); the counters go out through a `try_lock` that skips a round instead of
//!   waiting.
//! - **Stamps.** A packet is stamped with WASAPI's QPC position of its first frame. When the
//!   stream gives none (zero, or `AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR`), the packet is stamped
//!   from the clock minus its own length, and [`CaptureStats::clock_stamps`] counts it.
//! - **Device loss (PL-09).** Any read failure (`AUDCLNT_E_DEVICE_INVALIDATED` when a device is
//!   unplugged, the audio service restarting) drops the stream, sets
//!   [`CaptureStats::device_lost`] (the engine shows `HealthIssue::AudioDeviceLost`) and tries
//!   to reopen the same source every [`RESTART_MS`]. The track keeps running on silence
//!   meanwhile, so it stays aligned with the video; a new device continues it in a new segment
//!   (`TrackAssembler::restart`). A failure of the first open is returned by
//!   [`AudioCapture::start`] instead.
//! - **Whole-system fallback.** When the first open of the game's tree finds process
//!   loopback unavailable on this Windows ([`AudioError::LoopbackUnavailable`]), the track opens
//!   [`CaptureSource::WholeSystem`] instead, logs it once, and keeps that source for every
//!   reopen; [`AudioCapture::source`] says what opened. Only that error falls back: a timeout,
//!   device loss or any other failure is returned as before, and a reopen after a loss never
//!   falls back, it retries what was open.

use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::TimeBase;

use crate::AudioSink;
use crate::assembler::{Packet, PacketData, TrackAssembler};
use crate::error::AudioError;
use crate::platform::com::Apartment;
use crate::platform::event::{Event, Reset, Wake};
use crate::platform::mmcss::MmcssTask;
use crate::platform::wasapi::{CaptureStream, LoopbackTree, RawPacket};
use crate::timeline::TimelineStats;

/// The longest wait for a buffer event before the thread checks for silence.
pub const WAKE_MS: u32 = 100;
/// The interval between attempts to reopen a lost stream.
pub const RESTART_MS: u32 = 500;
/// Packets drained per wake-up at most; a one-second buffer of 10 ms packets holds 100.
const MAX_PACKETS_PER_WAKE: usize = 1000;

/// What a track captures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureSource {
    /// The game: the process tree of `pid`, through process loopback.
    GameTree { pid: u32 },
    /// Everything else the PC plays: process loopback of all but the tree of `pid`.
    AllButTree { pid: u32 },
    /// Everything the PC plays, in one mix: endpoint loopback of the default render endpoint.
    /// Opened only as the game track's fallback (module doc, Whole-system fallback).
    WholeSystem,
    /// A capture endpoint by id; `None` is the default capture endpoint of the communications role
    /// (the headset mic voice apps use).
    Microphone { device: Option<String> },
}

/// A capture thread's counters; all but `device_lost` only grow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureStats {
    pub packets: u64,
    /// Packets stamped from the clock because WASAPI gave no QPC position.
    pub clock_stamps: u64,
    /// 48 kHz frames handed to the sink.
    pub frames: u64,
    pub timeline: TimelineStats,
    /// The stream is gone and the thread is reopening it.
    pub device_lost: bool,
    pub device_losses: u64,
    pub restarts: u64,
}

/// A running capture thread of one track. Dropping it stops the thread and flushes the sink.
pub struct AudioCapture {
    track: AudioTrackKind,
    /// What opened: the asked source, or [`CaptureSource::WholeSystem`] for a fallen-back game.
    source: CaptureSource,
    stop: Arc<Event>,
    stats: Arc<Mutex<CaptureStats>>,
    thread: Option<JoinHandle<()>>,
}

impl AudioCapture {
    /// Opens `source` on a new thread and starts delivering blocks of `track` to `sink`.
    /// Returns once the stream runs, or with the error of the first open; the game's tree may
    /// open as the whole system (module doc, Whole-system fallback).
    pub fn start<S, C>(
        track: AudioTrackKind,
        source: CaptureSource,
        clock: C,
        sink: S,
    ) -> Result<Self, AudioError>
    where
        S: AudioSink + 'static,
        C: Clock + 'static,
    {
        let stop = Arc::new(Event::new(Reset::Manual)?);
        let stats = Arc::new(Mutex::new(CaptureStats::default()));
        let worker = Worker {
            track,
            source,
            clock,
            sink,
            stop: Arc::clone(&stop),
            shared: Arc::clone(&stats),
            stats: CaptureStats::default(),
        };
        let (ready, started) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name(format!("bsp-audio {}", track.text().source()))
            .spawn(move || worker.run(&ready))
            .map_err(|error| AudioError::Thread(error.to_string()))?;
        match started.recv() {
            Ok(Ok(source)) => Ok(Self { track, source, stop, stats, thread: Some(thread) }),
            Ok(Err(error)) => {
                join(track, thread);
                Err(error)
            }
            Err(_) => {
                join(track, thread);
                Err(AudioError::Thread("the capture thread ended before it started".to_owned()))
            }
        }
    }

    pub fn track(&self) -> AudioTrackKind {
        self.track
    }

    /// The source that opened, which a reopen keeps.
    pub fn source(&self) -> &CaptureSource {
        &self.source
    }

    /// The counters as of the thread's last wake-up (at most `WAKE_MS`, 100 ms, old while it
    /// runs).
    pub fn stats(&self) -> CaptureStats {
        match self.stats.lock() {
            Ok(stats) => *stats,
            Err(poisoned) => *poisoned.into_inner(),
        }
    }
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        self.stop.set();
        if let Some(thread) = self.thread.take() {
            join(self.track, thread);
        }
    }
}

fn join(track: AudioTrackKind, thread: JoinHandle<()>) {
    if thread.join().is_err() {
        tracing::error!("the {} capture thread panicked", track.text().source());
    }
}

impl CaptureSource {
    fn open(&self) -> Result<CaptureStream, AudioError> {
        match self {
            Self::GameTree { pid } => CaptureStream::process_loopback(*pid, LoopbackTree::Include),
            Self::AllButTree { pid } => {
                CaptureStream::process_loopback(*pid, LoopbackTree::Exclude)
            }
            Self::WholeSystem => CaptureStream::whole_system(),
            Self::Microphone { device } => CaptureStream::endpoint(device.as_deref()),
        }
    }
}

/// The first open of `source` through `open`: the game's tree falls back to the whole system
/// when process loopback is unavailable, nothing else falls back (module doc, Whole-system
/// fallback). Returns the source that opened with what `open` gave.
fn open_first<T>(
    source: &CaptureSource,
    mut open: impl FnMut(&CaptureSource) -> Result<T, AudioError>,
) -> Result<(CaptureSource, T), AudioError> {
    match open(source) {
        Ok(opened) => Ok((source.clone(), opened)),
        Err(unavailable @ AudioError::LoopbackUnavailable { .. })
            if matches!(source, CaptureSource::GameTree { .. }) =>
        {
            let fallback = CaptureSource::WholeSystem;
            let opened = open(&fallback)?;
            tracing::warn!(
                "the game track records the whole PC sound, every app in one mix: {unavailable}"
            );
            Ok((fallback, opened))
        }
        Err(error) => Err(error),
    }
}

/// The capture thread's state.
struct Worker<S, C> {
    track: AudioTrackKind,
    source: CaptureSource,
    clock: C,
    sink: S,
    stop: Arc<Event>,
    shared: Arc<Mutex<CaptureStats>>,
    stats: CaptureStats,
}

impl<S: AudioSink, C: Clock> Worker<S, C> {
    fn run(mut self, ready: &SyncSender<Result<CaptureSource, AudioError>>) {
        // Declared first, so it is released last, after every COM object of the stream.
        let apartment = match Apartment::enter() {
            Ok(apartment) => apartment,
            Err(error) => return report_start(ready, Err(error)),
        };
        let _mmcss = MmcssTask::join_audio();
        let opened = open_first(&self.source, CaptureSource::open).and_then(|(source, stream)| {
            let assembler = TrackAssembler::new(self.track, stream.format(), self.clock.now())?;
            Ok((source, stream, assembler))
        });
        match opened {
            Ok((source, stream, assembler)) => {
                self.source = source.clone();
                report_start(ready, Ok(source));
                self.serve(stream, assembler);
            }
            Err(error) => report_start(ready, Err(error)),
        }
        drop(apartment);
    }

    fn serve(&mut self, stream: CaptureStream, mut assembler: TrackAssembler) {
        let mut stream = Some(stream);
        loop {
            if let Some(active) = &stream {
                match active.wait(&self.stop, WAKE_MS) {
                    Wake::First => break,
                    Wake::Failed => {
                        tracing::error!(
                            "waiting on the {} stream failed",
                            self.track.text().source()
                        );
                        break;
                    }
                    Wake::Second | Wake::Timeout => {}
                }
                if let Err(error) = self.drain(active, &mut assembler) {
                    self.lose(&error);
                    stream = None;
                }
            } else {
                if self.stop.wait(RESTART_MS) {
                    break;
                }
                stream = self.reopen(&mut assembler);
            }
            assembler.idle(self.clock.now(), &mut self.sink);
            self.publish(&assembler);
        }
        drop(stream);
        self.sink.finish();
        self.publish(&assembler);
    }

    /// Reads every waiting packet into the assembler.
    fn drain(
        &mut self,
        stream: &CaptureStream,
        assembler: &mut TrackAssembler,
    ) -> Result<(), AudioError> {
        let rate = stream.format().rate;
        for _ in 0..MAX_PACKETS_PER_WAKE {
            let Self { clock, sink, stats, .. } = self;
            let read = stream.read(|raw| {
                let time = stamp(&raw, &*clock, rate, &mut stats.clock_stamps);
                let data = if raw.silent || raw.bytes.is_empty() {
                    PacketData::Silent { frames: raw.frames }
                } else {
                    PacketData::Samples(raw.bytes)
                };
                assembler.packet(Packet { time, data, discontinuity: raw.discontinuity }, sink);
            })?;
            if !read {
                break;
            }
            self.stats.packets += 1;
        }
        Ok(())
    }

    fn lose(&mut self, error: &AudioError) {
        self.stats.device_lost = true;
        self.stats.device_losses += 1;
        tracing::warn!("the {} stream is lost: {error}", self.track.text().source());
    }

    fn reopen(&mut self, assembler: &mut TrackAssembler) -> Option<CaptureStream> {
        let stream = match self.source.open() {
            Ok(stream) => stream,
            Err(error) => {
                tracing::debug!(
                    "reopening the {} stream failed: {error}",
                    self.track.text().source()
                );
                return None;
            }
        };
        if let Err(error) = assembler.restart(stream.format()) {
            tracing::warn!("the new {} device is not usable: {error}", self.track.text().source());
            return None;
        }
        self.stats.device_lost = false;
        self.stats.restarts += 1;
        tracing::info!("the {} stream is back", self.track.text().source());
        Some(stream)
    }

    fn publish(&mut self, assembler: &TrackAssembler) {
        self.stats.timeline = assembler.stats();
        self.stats.frames = assembler.emitted();
        if let Ok(mut shared) = self.shared.try_lock() {
            *shared = self.stats;
        }
    }
}

fn report_start(
    ready: &SyncSender<Result<CaptureSource, AudioError>>,
    result: Result<CaptureSource, AudioError>,
) {
    // The starter waits for exactly this message; it is gone only if it panicked.
    if ready.send(result).is_err() {
        tracing::warn!("the capture starter went away before the stream opened");
    }
}

/// The packet's capture time: WASAPI's QPC position, or the clock minus the packet's length.
fn stamp<C: Clock>(raw: &RawPacket<'_>, clock: &C, rate: u32, clock_stamps: &mut u64) -> Timestamp {
    if raw.qpc_hns != 0
        && !raw.timestamp_error
        && let Ok(hns) = i64::try_from(raw.qpc_hns)
    {
        return Timestamp::from_hns(hns);
    }
    *clock_stamps += 1;
    let length = TimeBase::new(1, rate).span_of(i64::from(raw.frames)).unwrap_or(TimeSpan::ZERO);
    clock.now() - length
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
