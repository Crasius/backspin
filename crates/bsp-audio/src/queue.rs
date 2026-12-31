//! The hand-over from a capture thread to the encoder thread: a bounded lock-free SPSC ring
//! (`rtrb`) of fixed chunks (PL-01, PL-02).
//!
//! - **Chunks of one AAC frame.** The producer gathers [`CHUNK_FRAMES`] (1024, one AAC frame)
//!   before it pushes, so the encoder thread turns one chunk into one packet. Each chunk carries
//!   its stream position and the QPC time of its first frame.
//! - **Capacity.** [`QUEUE_CHUNKS`] chunks, 5.5 s of audio, 2 MiB per track. Audio is never
//!   dropped by policy (PL-02): the queue is sized for the worst stall of the encoder thread we
//!   expect, a below-normal thread starved by a game at full load until Windows' starvation
//!   boost lifts it (about 4 s [docs: Windows Internals, "Priority boosts for CPU starvation"]).
//!   The size is our own budget.
//! - **Overflow.** When the ring is still full, the newest chunk is dropped and counted
//!   ([`QueueStats::lost_frames`], an alarm the engine shows). The consumer sees the hole in
//!   the positions and hands out silence for it on the right time, so a stall costs sound but
//!   never shifts the track against the video.
//! - **Wake.** The consumer registers its thread ([`AudioConsumer::wake_this_thread`]) and parks
//!   without a timeout while nothing waits; the producer unparks it once [`WAKE_CHUNKS`] chunks
//!   came since the last wake, when one was lost, and at the end of the capture. So the encoder
//!   thread wakes about 23 times a second a track instead of looking 100 times, and a packet
//!   reaches the replay ring at most one chunk (21 ms) later. While something waits for the
//!   next chunk ([`AudioConsumer::wake_for_each`]: a clip that is cut), each one wakes it. An
//!   unpark takes no lock and allocates nothing, and one that comes before the park makes it
//!   return at once.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::Thread;

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::TimeBase;

use crate::{AudioBlock, AudioSink, CHANNELS, SAMPLE_RATE};

/// Frames per chunk: one AAC frame.
pub const CHUNK_FRAMES: usize = 1024;
/// Chunks per queue: 5.46 s at 48 kHz.
pub const QUEUE_CHUNKS: usize = 256;
/// The chunks that wake the consumer (module doc, Wake). Our own number.
const WAKE_CHUNKS: usize = 2;

#[derive(Clone, Copy)]
struct Chunk {
    position: u64,
    time: Timestamp,
    frames: usize,
    samples: [f32; CHUNK_FRAMES * CHANNELS],
}

#[derive(Default)]
struct Counters {
    lost_chunks: AtomicU64,
    lost_frames: AtomicU64,
    max_depth: AtomicUsize,
    /// The consumer's thread, once it registered (module doc, Wake).
    consumer: OnceLock<Thread>,
    /// The next chunk wakes the consumer, however few came.
    urgent: AtomicBool,
    /// Rung after each push, for the device tests' wait ([`AudioConsumer::await_chunk`]).
    #[cfg(any(test, feature = "test-support"))]
    pushed: (std::sync::Mutex<()>, std::sync::Condvar),
}

/// The queue's counters since it was made; they only grow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueueStats {
    /// Chunks dropped because the ring was full; must stay 0.
    pub lost_chunks: u64,
    pub lost_frames: u64,
    /// The most chunks that were waiting at once.
    pub max_depth: usize,
}

/// Wakes the consumer (module doc, Wake), when dropped too: the capture ended.
struct Waker(Arc<Counters>);

impl Waker {
    fn wake(&self) {
        if let Some(thread) = self.0.consumer.get() {
            thread.unpark();
        }
    }
}

impl Drop for Waker {
    fn drop(&mut self) {
        self.wake();
    }
}

/// The capture thread's end; it is the [`AudioSink`] of the capture.
pub struct AudioProducer {
    ring: rtrb::Producer<Chunk>,
    staging: Box<Chunk>,
    origin: Option<Timestamp>,
    base: TimeBase,
    capacity: usize,
    counters: Arc<Counters>,
    /// The chunks sent since the consumer was woken.
    unannounced: usize,
    /// Last, so it drops after `ring`: the consumer it wakes sees the capture gone.
    waker: Waker,
}

/// The encoder thread's end.
pub struct AudioConsumer {
    ring: rtrb::Consumer<Chunk>,
    track: AudioTrackKind,
    base: TimeBase,
    next: Option<u64>,
    silence: Box<[f32]>,
    counters: Arc<Counters>,
}

/// A queue of `chunks` chunks for one track.
pub fn audio_queue(track: AudioTrackKind, chunks: usize) -> (AudioProducer, AudioConsumer) {
    let (producer, consumer) = rtrb::RingBuffer::new(chunks);
    let counters = Arc::new(Counters::default());
    let base = TimeBase::new(1, SAMPLE_RATE);
    let empty = Chunk {
        position: 0,
        time: Timestamp::default(),
        frames: 0,
        samples: [0.0; CHUNK_FRAMES * CHANNELS],
    };
    let producer = AudioProducer {
        ring: producer,
        staging: Box::new(empty),
        origin: None,
        base,
        capacity: chunks,
        counters: Arc::clone(&counters),
        unannounced: 0,
        waker: Waker(Arc::clone(&counters)),
    };
    let consumer = AudioConsumer {
        ring: consumer,
        track,
        base,
        next: None,
        silence: vec![0.0; CHUNK_FRAMES * CHANNELS].into_boxed_slice(),
        counters,
    };
    (producer, consumer)
}

impl AudioProducer {
    pub fn stats(&self) -> QueueStats {
        self.counters.snapshot()
    }

    fn send(&mut self) {
        let origin = self.origin.unwrap_or_default();
        let offset = i64::try_from(self.staging.position).unwrap_or(i64::MAX);
        self.staging.time = origin + self.base.span_of(offset).unwrap_or(TimeSpan::ZERO);
        let frames = self.staging.frames;
        self.unannounced += 1;
        if self.ring.push(*self.staging).is_ok() {
            let depth = self.capacity.saturating_sub(self.ring.slots());
            self.counters.max_depth.fetch_max(depth, Ordering::Relaxed);
        } else {
            self.counters.lost_chunks.fetch_add(1, Ordering::Relaxed);
            self.counters.lost_frames.fetch_add(frames as u64, Ordering::Relaxed);
            self.unannounced = WAKE_CHUNKS;
        }
        if self.unannounced >= WAKE_CHUNKS || self.counters.urgent.load(Ordering::Acquire) {
            self.unannounced = 0;
            self.waker.wake();
        }
        self.staging.position += frames as u64;
        self.staging.frames = 0;
        #[cfg(any(test, feature = "test-support"))]
        {
            let (lock, pushed) = &self.counters.pushed;
            let _held = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            pushed.notify_all();
        }
    }
}

impl AudioSink for AudioProducer {
    fn push(&mut self, block: AudioBlock<'_>) {
        self.origin.get_or_insert(block.time);
        let mut rest = block.frames;
        while !rest.is_empty() {
            let filled = self.staging.frames * CHANNELS;
            let room = CHUNK_FRAMES * CHANNELS - filled;
            let (now, later) = rest.split_at(room.min(rest.len()));
            self.staging.samples[filled..filled + now.len()].copy_from_slice(now);
            self.staging.frames += now.len() / CHANNELS;
            rest = later;
            if self.staging.frames == CHUNK_FRAMES {
                self.send();
            }
        }
    }

    fn finish(&mut self) {
        if self.staging.frames > 0 {
            self.send();
        }
        self.waker.wake();
    }
}

impl AudioConsumer {
    /// Makes the calling thread the one the producer wakes (module doc, Wake); called before its
    /// first look at the queue.
    pub fn wake_this_thread(&self) {
        // Each queue has one consumer thread, which registers once; a second call keeps it.
        let _registered = self.counters.consumer.set(std::thread::current());
    }

    /// Whether each chunk wakes this end from now on (module doc, Wake). A look at the queue after
    /// the call finds what came before it.
    pub fn wake_for_each(&self, each: bool) {
        self.counters.urgent.store(each, Ordering::Release);
    }

    /// Calls `f` with the next block and returns `true`, or returns `false` when nothing waits.
    /// Chunks lost to overflow come out as silence at their time, so blocks stay contiguous.
    pub fn pop(&mut self, f: impl FnOnce(AudioBlock<'_>)) -> bool {
        let Ok(read) = self.ring.read_chunk(1) else { return false };
        let (slots, _) = read.as_slices();
        let Some(chunk) = slots.first() else { return false };
        let expected = *self.next.get_or_insert(chunk.position);
        if chunk.position > expected {
            // Leave the chunk in the ring and fill the hole before it first.
            let missing = chunk.position - expected;
            let frames = usize::try_from(missing).unwrap_or(CHUNK_FRAMES).min(CHUNK_FRAMES);
            let back = self.base.span_of(i64::try_from(missing).unwrap_or(0));
            let time = chunk.time - back.unwrap_or(TimeSpan::ZERO);
            f(AudioBlock { track: self.track, time, frames: &self.silence[..frames * CHANNELS] });
            self.next = Some(expected + frames as u64);
            return true;
        }
        let block = AudioBlock {
            track: self.track,
            time: chunk.time,
            frames: &chunk.samples[..chunk.frames * CHANNELS],
        };
        f(block);
        self.next = Some(chunk.position + chunk.frames as u64);
        read.commit_all();
        true
    }

    /// Blocks until a chunk waits in the queue (a test seam: the device tests wait on the
    /// capture thread's pushes, not on a clock). The producer rings under the same lock after
    /// its push, so no push between the look and the wait is missed.
    #[cfg(any(test, feature = "test-support"))]
    pub fn await_chunk(&self) {
        let (lock, pushed) = &self.counters.pushed;
        let held = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _waiting = pushed
            .wait_while(held, |()| self.ring.is_empty())
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }

    /// The capture ended and every block was taken.
    pub fn is_finished(&self) -> bool {
        self.ring.is_abandoned() && self.ring.is_empty()
    }

    pub fn stats(&self) -> QueueStats {
        self.counters.snapshot()
    }
}

impl Counters {
    fn snapshot(&self) -> QueueStats {
        QueueStats {
            lost_chunks: self.lost_chunks.load(Ordering::Relaxed),
            lost_frames: self.lost_frames.load(Ordering::Relaxed),
            max_depth: self.max_depth.load(Ordering::Relaxed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> Timestamp {
        Timestamp::from_hns(3_000_000_000)
    }

    /// Pushes `frames` frames whose left sample is the frame number, in blocks of `block`.
    fn feed(producer: &mut AudioProducer, from: usize, frames: usize, block: usize) {
        let base = TimeBase::new(1, SAMPLE_RATE);
        let mut n = from;
        while n < from + frames {
            let len = block.min(from + frames - n);
            #[expect(clippy::cast_precision_loss, reason = "test frame numbers are small")]
            let samples: Vec<f32> = (n..n + len).flat_map(|i| [i as f32, 0.0]).collect();
            let time = start() + base.span_of(i64::try_from(n).unwrap()).unwrap();
            let track = AudioTrackKind::Game;
            producer.push(AudioBlock { track, time, frames: &samples });
            n += len;
        }
    }

    fn drain(consumer: &mut AudioConsumer) -> Vec<(Timestamp, Vec<f32>)> {
        let mut out = Vec::new();
        while consumer.pop(|b| out.push((b.time, b.frames.to_vec()))) {}
        out
    }

    #[test]
    fn blocks_cross_in_whole_chunks_with_their_stamps_and_finish_flushes_the_rest() {
        let (mut producer, mut consumer) = audio_queue(AudioTrackKind::Game, 8);
        feed(&mut producer, 0, 2_500, 480);
        let got = drain(&mut consumer);
        assert_eq!(got.len(), 2, "two full chunks, the rest waits");
        producer.finish();
        let rest = drain(&mut consumer);
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].1.len(), 2 * (2_500 - 2 * CHUNK_FRAMES));
        let base = TimeBase::new(1, SAMPLE_RATE);
        for (i, (time, samples)) in got.iter().chain(&rest).enumerate() {
            let first = i * CHUNK_FRAMES;
            assert_eq!(*time, start() + base.span_of(i64::try_from(first).unwrap()).unwrap());
            #[expect(clippy::cast_precision_loss, reason = "test frame numbers are small")]
            let first_sample = first as f32;
            assert_eq!(samples[0], first_sample);
        }
        drop(producer);
        assert!(consumer.is_finished());
        assert_eq!(consumer.stats().max_depth, 2);
    }

    /// The consumer parks without a timeout, so what it needs has to wake it: a batch, a chunk
    /// more than a batch at the end, and an end without one.
    #[test]
    fn a_parked_consumer_takes_every_chunk_and_the_end() {
        for frames in [0, CHUNK_FRAMES, 2 * CHUNK_FRAMES, 5 * CHUNK_FRAMES + 7] {
            let (mut producer, mut consumer) = audio_queue(AudioTrackKind::Game, 8);
            let (parks, parked) = std::sync::mpsc::channel();
            let reader = std::thread::spawn(move || {
                consumer.wake_this_thread();
                let mut taken = 0;
                loop {
                    taken += drain(&mut consumer).iter().map(|(_, s)| s.len() / 2).sum::<usize>();
                    if consumer.is_finished() {
                        return taken;
                    }
                    // The test ends with the channel; the reader goes on to its own end.
                    let _gone = parks.send(());
                    std::thread::park();
                }
            });
            parked.recv().unwrap();
            feed(&mut producer, 0, frames, 480);
            producer.finish();
            drop(producer);
            assert_eq!(reader.join().unwrap(), frames);
        }
    }

    /// A cut waits for the next chunk, whichever it is: one wakes the consumer then, where two are
    /// needed otherwise.
    #[test]
    fn a_single_chunk_wakes_a_consumer_that_asked_for_each() {
        let (mut producer, mut consumer) = audio_queue(AudioTrackKind::Game, 8);
        let (parks, parked) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            consumer.wake_this_thread();
            consumer.wake_for_each(true);
            parks.send(()).unwrap();
            while drain(&mut consumer).is_empty() {
                std::thread::park();
            }
        });
        parked.recv().unwrap();
        feed(&mut producer, 0, CHUNK_FRAMES, 480);
        reader.join().unwrap();
    }

    #[test]
    fn an_overflow_is_counted_and_comes_out_as_silence_on_its_time() {
        let (mut producer, mut consumer) = audio_queue(AudioTrackKind::Game, 2);
        // Three chunks into a ring of two: the third is lost.
        feed(&mut producer, 0, 3 * CHUNK_FRAMES, 1000);
        assert_eq!(producer.stats().lost_chunks, 1);
        assert_eq!(drain(&mut consumer).len(), 2);
        feed(&mut producer, 3 * CHUNK_FRAMES, CHUNK_FRAMES, 1000);
        let got = drain(&mut consumer);
        assert_eq!(got.len(), 2, "the hole as silence, then the fourth chunk");
        let base = TimeBase::new(1, SAMPLE_RATE);
        let at = |frames: usize| start() + base.span_of(i64::try_from(frames).unwrap()).unwrap();
        assert_eq!(got[0].0, at(2 * CHUNK_FRAMES));
        assert!(got[0].1.iter().all(|&s| s == 0.0));
        assert_eq!(got[1].0, at(3 * CHUNK_FRAMES));
        assert_eq!(consumer.stats().lost_frames, 1024);
    }
}
