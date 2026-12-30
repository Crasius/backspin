//! The encoder thread over queues the tests fill, without a capture: what wakes it, and what its
//! end leaves behind.

use bsp_audio::{AAC_FRAME, AudioBlock, AudioProducer, AudioSink, CHANNELS, SAMPLE_RATE};
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_model::units::ByteSize;

use super::*;
use crate::recording::feed::{FeedConsumer, feed};

/// The encoder thread on one game track, with the queue's other end and the counters.
fn running() -> (AudioTracks, AudioProducer, Arc<StageCounters>) {
    let (producer, consumer) = audio_queue(AudioTrackKind::Game, QUEUE_CHUNKS);
    let counters = Arc::new(StageCounters::default());
    let mut tracks =
        AudioTracks { captures: Vec::new(), counted: Vec::new(), commands: None, thread: None };
    let encoding = AudioEncoding {
        bitrate: Bitrate::from_kbps(160),
        clock: SharedClock::new(Arc::new(ManualClock::new(
            Timestamp::default(),
            WallTime::default(),
        ))),
        ring: Arc::new(SharedRing::new(ByteSize::from_mib(8), TimeSpan::from_secs(30))),
        specs: Arc::new(SessionSpecs::default()),
        counters: Arc::clone(&counters),
    };
    tracks.encode(vec![(AudioTrackKind::Game, consumer)], encoding).unwrap();
    (tracks, producer, counters)
}

/// Blocks until the encoder thread let the feed's other end go.
fn until_released(feed: &FeedConsumer) {
    while !feed.is_finished() {
        thread::park();
    }
}

/// A device that delivers nothing leaves the encoder thread parked without a timeout, so a
/// command has to wake it: each feed goes only once the thread takes the command after it.
#[test]
fn a_command_reaches_the_encoder_thread_while_no_sound_comes() {
    let (tracks, producer, counters) = running();
    let mut before: Option<FeedConsumer> = None;
    for _ in 0..50 {
        let (mut next, out) = feed(64);
        next.wakes(thread::current());
        assert!(tracks.command(AudioCommand::StartFeed(next)));
        if let Some(before) = before.replace(out) {
            until_released(&before);
        }
    }
    assert!(tracks.command(AudioCommand::StopFeed));
    until_released(&before.unwrap());
    drop(producer);
    tracks.stop(&counters);
}

/// The sound's last packets sit in the queue, in an unfinished chunk and in the AAC encoder when
/// the captures end; a recording gets all of them.
#[test]
fn the_end_of_the_captures_brings_every_packet_out() {
    for frames in [0, 1, AAC_FRAME, 3 * AAC_FRAME + 7, 2 * SAMPLE_RATE] {
        let (tracks, mut producer, counters) = running();
        let (recording, mut out) = feed(1 << 20);
        assert!(tracks.command(AudioCommand::StartFeed(recording)));
        let samples = vec![0.25; usize::try_from(frames).unwrap() * CHANNELS];
        let time = Timestamp::from_hns(10_000_000);
        producer.push(AudioBlock { track: AudioTrackKind::Game, time, frames: &samples });
        producer.finish();
        drop(producer);
        tracks.stop(&counters);
        let mut packets = 0;
        while out.next(&mut Vec::new(), |_| ()).is_some() {
            packets += 1;
        }
        assert_eq!(packets, frames.div_ceil(AAC_FRAME), "{frames} frames");
        assert!(out.is_finished());
    }
}
