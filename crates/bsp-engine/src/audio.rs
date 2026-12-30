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
//!   queue in turn, encodes, and hands each packet to its track's [`AudioRoute`]. With nothing
//!   queued it parks until a queue wakes it (`bsp_audio` module `queue`, Wake: every second chunk,
//!   43 ms of a track, and its end) or a command comes. A track ends when its capture has stopped and
//!   its queue is empty, after its encoder's last packets, and the thread with the last track.
//! - **Boundaries** (`crate::ring::order`). A clip's cut and a recording's end take effect, on
//!   each track by itself, behind the last chunk its queue held when the command came. The AAC
//!   encoder hands a packet out two chunks after it took the sound [measured: Windows 11 build
//!   26300, chunk `k` out with chunk `k + 2`], so the boundary is through two chunks later, 43 ms
//!   while a program plays and up to 100 ms while the capture fills in silence; the encoder is
//!   never ended for it. Meanwhile every chunk wakes the thread. A track that brings none for
//!   [`SOUND_WAIT`] (its device is being opened again) holds nothing up any longer: the cut is told,
//!   and the packets still reach the ring when it goes on. Pictures that
//!   end before their recording does ([`AudioCommand::EndFeed`]: another format) end its sound at
//!   that time, on each track once it has come that far.
//! - **A feed per track.** Each track writes into its own feed of a recording, so its order in time
//!   holds whatever the other tracks do (`recording::writer`, Loop).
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
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_audio::{
    AacEncoder, AudioCapture, AudioConsumer, CaptureSource, QUEUE_CHUNKS, audio_queue,
};
use bsp_media::{AudioSpec, TrackSpec};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::Bitrate;

use crate::clips::timeline::{AudioPublished, SessionSpecs};
use crate::clock::SharedClock;
use crate::frame::outbox::Outbox;
use crate::recording::AudioFeeds;
use crate::ring::order::Answer;
use crate::ring::{AudioRoute, SharedRing};
use crate::stats::StageCounters;

const PUBLISH_EVERY: TimeSpan = TimeSpan::from_secs(1);
/// Commands the thread may have waiting: a recording's start and stop and two cuts; every wake
/// empties the channel, and what finds no place waits before it (`crate::frame::outbox`).
const COMMANDS: usize = 4;
/// How long a track may bring nothing while a boundary waits for it (module doc, Boundaries), our
/// own number: twice the time between two tries to open a lost device, each of which fills the
/// track up with silence (`bsp_audio::RESTART_MS`).
const SOUND_WAIT: TimeSpan = TimeSpan::from_secs(1);

/// What the control thread tells the encoder thread.
pub(crate) enum AudioCommand {
    /// A recording starts: each track's packets go into its feed too.
    StartFeed(AudioFeeds),
    /// The recording ends behind the sound that waits now (module doc, Boundaries).
    StopFeed,
    /// The recording's pictures ended at this time, and its sound ends with them on each track,
    /// which may still have to come that far (module doc, Boundaries).
    EndFeed(Timestamp),
    /// Answer once the sound that waits now is in the ring (module doc, Boundaries).
    Cut(Answer),
}

/// What a session's audio starts from.
pub(crate) struct AudioStart {
    pub(crate) sources: Vec<(AudioTrackKind, CaptureSource)>,
    pub(crate) encoding: AudioEncoding,
}

/// What the encoder thread works with.
pub(crate) struct AudioEncoding {
    pub(crate) bitrate: Bitrate,
    pub(crate) clock: SharedClock,
    /// For its packets and for a generation an audio spec begins (module doc, Specs).
    pub(crate) ring: Arc<SharedRing>,
    pub(crate) specs: Arc<SessionSpecs>,
    pub(crate) counters: Arc<StageCounters>,
}

/// The running audio of a session.
pub(crate) struct AudioTracks {
    captures: Vec<AudioCapture>,
    /// The capture glitches already counted, per capture.
    counted: Vec<u64>,
    commands: Option<Outbox<AudioCommand>>,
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
            match AudioCapture::start(track, source, start.encoding.clock.clone(), producer) {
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
        if !consumers.is_empty()
            && let Err(error) = tracks.encode(consumers, start.encoding)
        {
            failed.push((AudioTrackKind::Game, format!("audio encoder thread: {error}")));
        }
        (tracks, failed)
    }

    /// Starts the encoder thread over the captures' queues.
    fn encode(
        &mut self,
        consumers: Vec<(AudioTrackKind, AudioConsumer)>,
        encoding: AudioEncoding,
    ) -> std::io::Result<()> {
        let (commands, receiver) = mpsc::sync_channel(COMMANDS);
        let encoder = EncoderThread { encoding, commands: receiver };
        let thread = thread::Builder::new()
            .name("bsp-engine audio".to_owned())
            .spawn(move || encoder.run(consumers))?;
        self.thread = Some(thread);
        self.commands = Some(Outbox::new(commands));
        Ok(())
    }

    /// Hands `command` to the encoder thread and wakes it; `false` when there is none, for a
    /// session without sound.
    pub(crate) fn command(&self, command: AudioCommand) -> bool {
        let (Some(commands), Some(thread)) = (&self.commands, &self.thread) else { return false };
        let sent = commands.send(command);
        thread.thread().unpark();
        sent
    }

    /// Hands on the commands that found no place before (`crate::frame::outbox`).
    pub(crate) fn flush(&self) {
        if self.commands.as_ref().is_some_and(|commands| !commands.flush()) {
            tracing::error!("the audio encoder thread is gone with commands that waited for it");
        }
    }

    /// Whether a thread encodes a track.
    pub(crate) const fn encodes(&self) -> bool {
        self.commands.is_some()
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

    /// Ends the captures: no sound comes after it, and their queues end with what came. The thread
    /// gets what waits for it before, so that it ends no track ahead of a command.
    pub(crate) fn end_captures(&mut self, counters: &StageCounters) {
        if let Some(commands) = &self.commands {
            commands.finish();
        }
        self.publish_glitches(counters);
        self.captures.clear();
        self.counted.clear();
    }

    /// [`Self::end_captures`], then waits for the encoder's last packets.
    pub(crate) fn stop(mut self, counters: &StageCounters) {
        self.end_captures(counters);
        self.commands = None;
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the audio encoder thread panicked");
        }
    }
}

struct EncoderThread {
    encoding: AudioEncoding,
    commands: Receiver<AudioCommand>,
}

struct Track {
    kind: AudioTrackKind,
    consumer: AudioConsumer,
    encoder: AacEncoder,
    route: AudioRoute,
    /// Since when a boundary waits for a track that brings nothing ([`SOUND_WAIT`]).
    silent: Option<Timestamp>,
    lost_counted: u64,
}

impl EncoderThread {
    fn run(self, consumers: Vec<(AudioTrackKind, AudioConsumer)>) {
        let mut tracks: Vec<Track> =
            consumers.into_iter().filter_map(|(kind, c)| self.track(kind, c)).collect();
        for track in &tracks {
            track.consumer.wake_this_thread();
        }
        let mut published = self.encoding.clock.now();
        while !tracks.is_empty() {
            let commanded = self.commands(&mut tracks);
            let worked = encode_waiting(&mut tracks);
            if tracks.iter().any(|track| track.consumer.is_finished()) {
                // What was sent before the capture ended; the look above may have come before both.
                self.commands(&mut tracks);
                self.publish(&mut tracks);
                tracks.extract_if(.., |track| track.consumer.is_finished()).for_each(finish);
                continue;
            }
            let now = self.encoding.clock.now();
            if now.since(published) >= PUBLISH_EVERY {
                published = now;
                self.publish(&mut tracks);
            }
            if !worked && !commanded {
                wait_for_sound(&mut tracks, now);
            }
        }
    }

    /// Takes what the control thread asked for; whether there was something. An end and a cut come
    /// behind the sound that waits then (module doc, Boundaries), a start before it: a thread that
    /// got no processor for a while finds sound of after the start there.
    fn commands(&self, tracks: &mut [Track]) -> bool {
        let mut taken = false;
        while let Ok(command) = self.commands.try_recv() {
            taken = true;
            if !matches!(command, AudioCommand::StartFeed(_)) {
                encode_waiting(tracks);
            }
            match command {
                // The feed of a track that does not run ends here.
                AudioCommand::StartFeed(feeds) => {
                    for (kind, feed) in feeds {
                        if let Some(track) = tracks.iter_mut().find(|track| track.kind == kind) {
                            track.route.attach(feed);
                        }
                    }
                }
                AudioCommand::StopFeed => {
                    for track in tracks.iter_mut() {
                        track.route.detach();
                    }
                }
                AudioCommand::EndFeed(at) => {
                    for track in tracks.iter_mut() {
                        track.route.end_at(at);
                    }
                }
                AudioCommand::Cut(answer) => {
                    for track in tracks.iter_mut() {
                        track.route.cut(answer.clone());
                    }
                    // The tracks that are over brought all they had.
                    answer.through(None);
                }
            }
        }
        taken
    }

    /// The encoder of one track, its spec published; `None` (logged) when Media Foundation fails.
    fn track(&self, kind: AudioTrackKind, consumer: AudioConsumer) -> Option<Track> {
        let encoder = AacEncoder::new(self.encoding.bitrate)
            .inspect_err(|e| {
                tracing::error!("no AAC encoder for the {} track: {e}", kind.text().source());
            })
            .ok()?;
        let spec = AudioSpec::new(kind, encoder.audio_specific_config(), bsp_audio::AAC_PRIMING)
            .inspect_err(|e| {
                tracing::error!("the {} track's AAC config: {e}", kind.text().source());
            })
            .ok()?;
        let published =
            self.encoding.specs.publish_audio(TrackSpec::Audio(spec), |specs, video| {
                self.encoding.ring.start_over(specs, video);
            });
        if published == AudioPublished::Differs {
            tracing::warn!(
                "the {} track's AAC config changed: the replay buffer starts over",
                kind.text().source()
            );
        }
        let route = AudioRoute::new(Arc::clone(&self.encoding.ring), kind);
        Some(Track { kind, consumer, encoder, route, silent: None, lost_counted: 0 })
    }

    fn publish(&self, tracks: &mut [Track]) {
        for track in tracks {
            let lost = track.consumer.stats().lost_chunks;
            StageCounters::add(
                &self.encoding.counters.audio_glitches,
                lost.saturating_sub(track.lost_counted),
            );
            track.lost_counted = lost.max(track.lost_counted);
        }
    }
}

/// Ends a track whose capture ended: everything its encoder still holds goes where it belongs.
fn finish(track: Track) {
    let Track { kind, encoder, mut route, .. } = track;
    if let Err(error) = encoder.finish(|packet| route.packet(packet.time, packet.data)) {
        tracing::warn!("the {} AAC encoder did not finish cleanly: {error}", kind.text().source());
    }
    route.lose();
}

/// Encodes everything the tracks' queues hold; whether that was something.
fn encode_waiting(tracks: &mut [Track]) -> bool {
    let mut worked = false;
    for track in tracks {
        while encode_next(track) {
            track.silent = None;
            worked = true;
        }
    }
    worked
}

/// Parks until sound or a command comes. While a boundary waits (module doc, Boundaries), the next
/// chunk of its track is enough, and past [`SOUND_WAIT`] without one the wait ends.
fn wait_for_sound(tracks: &mut [Track], now: Timestamp) {
    let mut bound = false;
    for track in tracks.iter_mut() {
        let is_silent =
            |silent: &mut Option<Timestamp>| now.since(*silent.get_or_insert(now)) >= SOUND_WAIT;
        if track.route.waits() && is_silent(&mut track.silent) {
            tracing::warn!("the {} track brings no sound for a cut", track.kind.text().source());
            track.route.give_up();
            track.silent = None;
        }
        let waits = track.route.waits();
        track.consumer.wake_for_each(waits);
        bound |= waits;
    }
    if !bound {
        thread::park();
    } else if !encode_waiting(tracks) {
        // Looked again: a chunk that came before the wake was asked for wakes nobody.
        thread::park_timeout(Duration::from_millis(SOUND_WAIT.as_millis().unsigned_abs()));
    }
}

/// Encodes the track's next block; `false` when none waits.
fn encode_next(track: &mut Track) -> bool {
    let Track { kind, consumer, encoder, route, .. } = track;
    let mut failed = None;
    let popped = consumer.pop(|block| {
        #[cfg(test)]
        let _stage = crate::stages::AUDIO_ENCODE.time();
        route.submitted(block.time);
        let encoded = encoder.encode(block, |packet| {
            #[cfg(test)]
            let _stage = crate::stages::AUDIO_ROUTE.time();
            route.packet(packet.time, packet.data);
        });
        failed = encoded.err();
    });
    if let Some(error) = failed {
        route.refused();
        tracing::warn!("the {} AAC encoder dropped a block: {error}", kind.text().source());
    }
    popped
}

#[cfg(test)]
#[path = "audio_tests.rs"]
pub(crate) mod tests;
