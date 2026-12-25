//! The audio path of a session (crate doc, Threads): one bsp-audio capture thread per enabled
//! track into its queue, and one encoder thread for every track.
//!
//! - **Tracks.** The game's process tree (`GameTree`), everything else the PC plays
//!   (`AllButTree`) and the microphone (the settings' endpoint, else the communications default),
//!   as the settings enable them: the game's by default, the other two only once the user turned
//!   them on. A track that does not open is left out of the session and reported
//!   (`CommandFailed`); the others run.
//! - **Whole-system fallback.** Where Windows has no process loopback, the game track
//!   opens as the whole PC sound (`bsp_audio` module `capture`, Whole-system fallback); the
//!   other-apps track is then left out with one log line, since it would repeat that mix, and
//!   the microphone stays a track of its own. The game track opens first (`config::audio_sources`
//!   keeps the track order), so the choice is made before the other-apps track would open.
//!   Health shows it as the note `GameAudioWholeSystem` while the track runs (`crate::health`).
//! - **Encoder thread.** Creates an `AacEncoder` per track (not `Send`, so on this thread) at the
//!   supported bitrate nearest to the setting, publishes each track's `AudioSpec`, then pops every
//!   queue in turn, encodes, and hands each packet to the [`AudioRoute`]. With nothing queued it
//!   waits up to [`IDLE_WAIT`] (a queue chunk is 21 ms of audio, so the queues never come near
//!   their 5.46 s). It ends when every capture has stopped and its queue is empty, after the
//!   encoders' last packets.
//! - **Specs** (`clips::timeline`, One audio spec per kind). A session's audio starts anew at
//!   every resume of its parked replay buffer (`control::live`, Park and resume), and each start
//!   publishes its tracks' specs again: the kept spec of a kind stays. One that differs from it
//!   begins a generation (`crate::ring`, Generations): the ring is cleared first, then the spec
//!   is replaced (`SessionSpecs::publish_audio`), so no clip pairs the new spec with the old
//!   packets. The other order once let a clip between the two steps carry the new
//!   `AudioSpecificConfig` over packets encoded with the old one.
//!   Whether two starts of one session can differ (the `AudioSpecificConfig` names the profile,
//!   rate and channels, not the bitrate) is untested; the rule keeps the file right either way.
//! - **Glitches.** The queues' lost chunks (from this thread) and the captures' discontinuities,
//!   resyncs and device losses (from the control thread's 1 Hz tick) add up to `audio_glitches`.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_audio::{
    AacEncoder, AudioCapture, AudioConsumer, CaptureSource, QUEUE_CHUNKS, audio_queue,
};
use bsp_media::{AudioSpec, TrackSpec};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{Clock, TimeSpan};
use bsp_model::units::Bitrate;

use crate::clips::timeline::{AudioPublished, SessionSpecs};
use crate::clock::SharedClock;
use crate::recording::feed::FeedProducer;
use crate::ring::{AudioRoute, SharedRing};
use crate::stats::StageCounters;

const IDLE_WAIT: Duration = Duration::from_millis(10);
const PUBLISH_EVERY: TimeSpan = TimeSpan::from_secs(1);
const COMMANDS: usize = 4;

pub(crate) enum AudioCommand {
    StartFeed(FeedProducer),
    StopFeed,
}

/// What a session's audio starts from.
pub(crate) struct AudioStart {
    pub(crate) sources: Vec<(AudioTrackKind, CaptureSource)>,
    pub(crate) bitrate: Bitrate,
    pub(crate) clock: SharedClock,
    pub(crate) ring: Arc<SharedRing>,
    pub(crate) specs: Arc<SessionSpecs>,
    pub(crate) counters: Arc<StageCounters>,
}

/// The running audio of a session.
pub(crate) struct AudioTracks {
    captures: Vec<AudioCapture>,
    /// The capture glitches already counted, per capture.
    counted: Vec<u64>,
    commands: Option<SyncSender<AudioCommand>>,
    thread: Option<JoinHandle<()>>,
}

impl AudioTracks {
    /// Starts every track that opens; the others come back with their error.
    pub(crate) fn start(start: AudioStart) -> (Self, Vec<(AudioTrackKind, String)>) {
        let mut captures = Vec::with_capacity(start.sources.len());
        let mut consumers = Vec::with_capacity(start.sources.len());
        let mut failed = Vec::new();
        let mut whole_system = false;
        for (track, source) in start.sources {
            if whole_system && matches!(source, CaptureSource::AllButTree { .. }) {
                tracing::info!(
                    "the {} track is left out: the game track holds the whole PC sound",
                    track.text().source()
                );
                continue;
            }
            let (producer, consumer) = audio_queue(track, QUEUE_CHUNKS);
            match AudioCapture::start(track, source, start.clock.clone(), producer) {
                Ok(capture) => {
                    whole_system |= *capture.source() == CaptureSource::WholeSystem;
                    captures.push(capture);
                    consumers.push((track, consumer));
                }
                Err(error) => failed.push((track, error.to_string())),
            }
        }
        let mut tracks =
            Self { counted: vec![0; captures.len()], captures, commands: None, thread: None };
        if consumers.is_empty() {
            return (tracks, failed);
        }
        let (commands, receiver) = mpsc::sync_channel(COMMANDS);
        let route = AudioRoute::new(Arc::clone(&start.ring));
        let encoder = EncoderThread {
            bitrate: start.bitrate,
            clock: start.clock,
            ring: start.ring,
            specs: start.specs,
            counters: start.counters,
            commands: receiver,
        };
        match thread::Builder::new()
            .name("bsp-engine audio".to_owned())
            .spawn(move || encoder.run(consumers, route))
        {
            Ok(thread) => {
                tracks.thread = Some(thread);
                tracks.commands = Some(commands);
            }
            Err(error) => {
                failed.push((AudioTrackKind::Game, format!("audio encoder thread: {error}")));
            }
        }
        (tracks, failed)
    }

    /// Hands `command` to the encoder thread; `false` when there is none or its queue is full.
    pub(crate) fn command(&self, command: AudioCommand) -> bool {
        self.commands.as_ref().is_some_and(|c| c.try_send(command).is_ok())
    }

    /// Whether the game track records the whole PC sound (module doc, Whole-system fallback).
    pub(crate) fn game_whole_system(&self) -> bool {
        self.captures.iter().any(|capture| *capture.source() == CaptureSource::WholeSystem)
    }

    /// The tracks whose device is lost now.
    pub(crate) fn lost_devices(&self) -> Vec<AudioTrackKind> {
        self.captures.iter().filter(|c| c.stats().device_lost).map(AudioCapture::track).collect()
    }

    /// Adds the captures' new discontinuities, resyncs and device losses to `audio_glitches`.
    pub(crate) fn publish_glitches(&mut self, counters: &StageCounters) {
        for (capture, counted) in self.captures.iter().zip(&mut self.counted) {
            let stats = capture.stats();
            let glitches =
                stats.timeline.discontinuities + stats.timeline.resyncs + stats.device_losses;
            StageCounters::add(&counters.audio_glitches, glitches.saturating_sub(*counted));
            *counted = glitches.max(*counted);
        }
    }

    /// Stops the captures (their queues end), then waits for the encoder's last packets.
    pub(crate) fn stop(mut self, counters: &StageCounters) {
        self.publish_glitches(counters);
        self.captures.clear();
        self.commands = None;
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the audio encoder thread panicked");
        }
    }
}

struct EncoderThread {
    bitrate: Bitrate,
    clock: SharedClock,
    /// For a generation an audio spec begins (module doc, Specs).
    ring: Arc<SharedRing>,
    specs: Arc<SessionSpecs>,
    counters: Arc<StageCounters>,
    commands: Receiver<AudioCommand>,
}

struct Track {
    kind: AudioTrackKind,
    consumer: AudioConsumer,
    encoder: AacEncoder,
    lost_counted: u64,
}

impl EncoderThread {
    fn run(self, consumers: Vec<(AudioTrackKind, AudioConsumer)>, mut route: AudioRoute) {
        let mut tracks: Vec<Track> =
            consumers.into_iter().filter_map(|(kind, c)| self.track(kind, c)).collect();
        let mut published = self.clock.now();
        while !tracks.iter().all(|t| t.consumer.is_finished()) {
            while let Ok(command) = self.commands.try_recv() {
                match command {
                    AudioCommand::StartFeed(feed) => route.set_feed(Some(feed)),
                    AudioCommand::StopFeed => route.set_feed(None),
                }
            }
            let mut worked = false;
            for track in &mut tracks {
                while encode_next(track, &mut route) {
                    worked = true;
                }
            }
            let now = self.clock.now();
            if now.since(published) >= PUBLISH_EVERY {
                published = now;
                self.publish(&mut tracks);
            }
            if !worked {
                thread::park_timeout(IDLE_WAIT);
            }
        }
        self.publish(&mut tracks);
        for track in tracks {
            let kind = track.kind;
            let finished =
                track.encoder.finish(|packet| route.packet(kind, packet.time, packet.data));
            if let Err(error) = finished {
                tracing::warn!(
                    "the {} AAC encoder did not finish cleanly: {error}",
                    kind.text().source()
                );
            }
        }
    }

    /// The encoder of one track, its spec published; `None` (logged) when Media Foundation fails.
    fn track(&self, kind: AudioTrackKind, consumer: AudioConsumer) -> Option<Track> {
        let encoder = AacEncoder::new(self.bitrate)
            .inspect_err(|e| {
                tracing::error!("no AAC encoder for the {} track: {e}", kind.text().source());
            })
            .ok()?;
        let spec = AudioSpec::new(kind, encoder.audio_specific_config(), bsp_audio::AAC_PRIMING)
            .inspect_err(|e| {
                tracing::error!("the {} track's AAC config: {e}", kind.text().source());
            })
            .ok()?;
        let published = self.specs.publish_audio(TrackSpec::Audio(spec), |specs, video| {
            self.ring.start_over(specs, video);
        });
        if published == AudioPublished::Differs {
            tracing::warn!(
                "the {} track's AAC config changed: the replay buffer starts over",
                kind.text().source()
            );
        }
        Some(Track { kind, consumer, encoder, lost_counted: 0 })
    }

    fn publish(&self, tracks: &mut [Track]) {
        for track in tracks {
            let lost = track.consumer.stats().lost_chunks;
            StageCounters::add(
                &self.counters.audio_glitches,
                lost.saturating_sub(track.lost_counted),
            );
            track.lost_counted = lost.max(track.lost_counted);
        }
    }
}

/// Encodes the track's next block; `false` when none waits.
fn encode_next(track: &mut Track, route: &mut AudioRoute) -> bool {
    let Track { kind, consumer, encoder, .. } = track;
    let kind = *kind;
    let mut failed = None;
    let popped = consumer.pop(|block| {
        #[cfg(test)]
        let _stage = crate::stages::AUDIO_ENCODE.time();
        let encoded = encoder.encode(block, |packet| {
            #[cfg(test)]
            let _stage = crate::stages::AUDIO_ROUTE.time();
            route.packet(kind, packet.time, packet.data);
        });
        failed = encoded.err();
    });
    if let Some(error) = failed {
        tracing::warn!("the {} AAC encoder dropped a block: {error}", kind.text().source());
    }
    popped
}
