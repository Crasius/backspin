//! RS-ENG-02: every per-buffer step of the audio path allocates nothing after warm-up. Each test
//! warms a step up, then runs 10 000 steps under the counting allocator. The allocator sees
//! Rust allocations only; what Media Foundation allocates inside its own DLLs is outside it.

use bsp_audio::timeline::Timeline;
use bsp_audio::{
    AacEncoder, AudioBlock, AudioSink, CHUNK_FRAMES, LevelMeter, METER_FRAMES, Packet, PacketData,
    QUEUE_CHUNKS, SampleKind, SourceFormat, TrackAssembler, audio_queue,
};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, TimeBase};
use bsp_testkit::{CountingAllocator, count_allocations};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const STEPS: u64 = 10_000;

fn start() -> Timestamp {
    Timestamp::from_hns(1_000_000_000)
}

/// Counts frames and keeps nothing.
struct Discard(u64);

impl AudioSink for Discard {
    fn push(&mut self, block: AudioBlock<'_>) {
        self.0 += block.frame_count() as u64;
    }
}

#[test]
fn metering_the_microphone_allocates_nothing() {
    let mut levels = 0_u64;
    let mut meter = LevelMeter::new(|_| levels += 1);
    let frames = vec![0.25_f32; 480 * 2];
    let block = AudioBlock { track: AudioTrackKind::Microphone, time: start(), frames: &frames };
    meter.push(block);
    let ((), allocations) = count_allocations(|| {
        for _ in 0..STEPS {
            meter.push(block);
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!(levels, (STEPS + 1) * 480 / METER_FRAMES as u64);
}

#[test]
fn placing_packets_on_the_timeline_allocates_nothing() {
    let mut timeline = Timeline::new(48_000, start());
    let base = TimeBase::new(1, 48_000);
    let at = |k: u64| start() + base.span_of(i64::try_from(k * 480).unwrap()).unwrap();
    timeline.place(at(0), 480, false);
    let ((), allocations) = count_allocations(|| {
        for k in 1..=STEPS {
            timeline.place(at(k), 480, false);
            timeline.idle(at(k));
        }
    });
    assert_eq!(allocations, 0);
}

#[test]
fn a_44k_mono_microphone_track_allocates_nothing_per_packet() {
    let format = SourceFormat { rate: 44_100, channels: 1, kind: SampleKind::I16 };
    let mut track = TrackAssembler::new(AudioTrackKind::Microphone, format, start()).unwrap();
    let mut sink = Discard(0);
    // 1 ms packets: 44.1 frames, alternating 44 and 45 frames.
    let bytes = [0x10_u8; 2 * 45];
    let base = TimeBase::new(1, 44_100);
    let mut frame = 0_u64;
    let mut step = |track: &mut TrackAssembler, sink: &mut Discard, k: u64| {
        let frames = if k.is_multiple_of(10) { 45 } else { 44 };
        let time = start() + base.span_of(i64::try_from(frame).unwrap()).unwrap();
        let data = PacketData::Samples(&bytes[..2 * frames]);
        track.packet(Packet { time, data, discontinuity: false }, sink);
        frame += frames as u64;
    };
    for k in 0..100 {
        step(&mut track, &mut sink, k);
    }
    let ((), allocations) = count_allocations(|| {
        for k in 100..100 + STEPS {
            step(&mut track, &mut sink, k);
        }
    });
    assert_eq!(allocations, 0);
    assert!(sink.0 > 400_000, "about ten seconds came out: {}", sink.0);
}

#[test]
fn the_queue_moves_blocks_without_allocating() {
    let (mut producer, mut consumer) = audio_queue(AudioTrackKind::Game, QUEUE_CHUNKS);
    let frames = vec![0.25_f32; 2 * 480];
    let base = TimeBase::new(1, 48_000);
    let mut popped = 0_u64;
    let mut step = |k: u64, popped: &mut u64| {
        let time = start() + base.span_of(i64::try_from(k * 480).unwrap()).unwrap();
        producer.push(AudioBlock { track: AudioTrackKind::Game, time, frames: &frames });
        while consumer.pop(|block| *popped += block.frame_count() as u64) {}
    };
    step(0, &mut popped);
    let ((), allocations) = count_allocations(|| {
        for k in 1..=STEPS {
            step(k, &mut popped);
        }
    });
    assert_eq!(allocations, 0);
    assert!(popped >= STEPS * 480 - CHUNK_FRAMES as u64);
}

#[test]
fn encoding_aac_allocates_nothing_per_packet() {
    let mut encoder = AacEncoder::new(Bitrate::from_kbps(192)).unwrap();
    let frames = vec![0.1_f32; 2 * 1024];
    let base = TimeBase::new(1, 48_000);
    let mut bytes = 0_usize;
    let step = |encoder: &mut AacEncoder, k: u64, bytes: &mut usize| {
        let offset = base.span_of(i64::try_from(k * 1024).unwrap()).unwrap_or(TimeSpan::ZERO);
        let block =
            AudioBlock { track: AudioTrackKind::Game, time: start() + offset, frames: &frames };
        encoder.encode(block, |packet| *bytes += packet.data.len()).unwrap();
    };
    for k in 0..10 {
        step(&mut encoder, k, &mut bytes);
    }
    let ((), allocations) = count_allocations(|| {
        for k in 10..10 + STEPS {
            step(&mut encoder, k, &mut bytes);
        }
    });
    assert_eq!(allocations, 0);
    assert!(bytes > 0);
}
