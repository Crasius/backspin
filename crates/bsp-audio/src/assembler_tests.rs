use std::f64::consts::TAU;

use super::*;
use crate::convert::SampleKind;

/// Keeps every block's stamp and samples.
#[derive(Default)]
struct Collect {
    blocks: Vec<(Timestamp, usize)>,
    samples: Vec<f32>,
}

impl AudioSink for Collect {
    fn push(&mut self, block: AudioBlock<'_>) {
        self.blocks.push((block.time, block.frame_count()));
        self.samples.extend_from_slice(block.frames);
    }
}

impl Collect {
    /// Every block starts exactly where the previous one ended, on the 48 kHz grid.
    fn assert_contiguous(&self, start: Timestamp) {
        let base = TimeBase::new(1, SAMPLE_RATE);
        let mut frames = 0_i64;
        for &(time, count) in &self.blocks {
            assert_eq!(time, start + base.span_of(frames).unwrap(), "block at frame {frames}");
            frames += i64::try_from(count).unwrap();
        }
    }
}

fn start() -> Timestamp {
    Timestamp::from_hns(5_000_000_000)
}

fn stamp(rate: u32, frame: u64) -> Timestamp {
    start() + TimeBase::new(1, rate).span_of(i64::try_from(frame).unwrap()).unwrap()
}

#[test]
fn a_44k_mono_microphone_comes_out_as_48k_stereo_on_its_capture_times() {
    let format = SourceFormat { rate: 44_100, channels: 1, kind: SampleKind::I16 };
    let mut track = TrackAssembler::new(AudioTrackKind::Microphone, format, start()).unwrap();
    let mut sink = Collect::default();
    let mut frame = 0_u64;
    for _ in 0..100 {
        let bytes: Vec<u8> = (frame..frame + 441)
            .flat_map(|n| {
                #[expect(clippy::cast_precision_loss, reason = "test positions are small")]
                let t = n as f64 / 44_100.0;
                #[expect(clippy::cast_possible_truncation, reason = "scaled into the i16 range")]
                let value = (16_000.0 * (TAU * 1000.0 * t).sin()).round() as i16;
                value.to_le_bytes()
            })
            .collect();
        let data = PacketData::Samples(&bytes);
        track.packet(Packet { time: stamp(44_100, frame), data, discontinuity: false }, &mut sink);
        frame += 441;
    }
    sink.assert_contiguous(start());
    let frames = sink.samples.len() / 2;
    assert_eq!(u64::try_from(frames).unwrap(), track.emitted());
    // One second of input; the resampler holds back its half kernel (about 26 frames).
    assert!((47_900..48_000).contains(&frames), "{frames}");
    let amplitude = 16_000.0 / 32_768.0;
    for (m, &[left, right]) in sink.samples.as_chunks::<2>().0.iter().enumerate().skip(100) {
        let t = f64::from(u32::try_from(m).unwrap()) / 48_000.0;
        let want = amplitude * (TAU * 1000.0 * t).sin();
        assert!((f64::from(left) - want).abs() < 1e-3, "frame {m}");
        assert!((left - right).abs() < f32::EPSILON, "mono is duplicated");
    }
    assert_eq!(track.stats().resyncs, 0);
}

#[test]
fn silent_packets_and_gaps_become_zeros_on_the_grid() {
    let format = SourceFormat::FLOAT_STEREO_48K;
    let mut track = TrackAssembler::new(AudioTrackKind::Game, format, start()).unwrap();
    let mut sink = Collect::default();
    let loud: Vec<u8> = [0.5_f32; 960].iter().flat_map(|s| s.to_le_bytes()).collect();
    let packet = |frame, data| Packet { time: stamp(48_000, frame), data, discontinuity: false };
    track.packet(packet(0, PacketData::Samples(&loud)), &mut sink);
    track.packet(packet(480, PacketData::Silent { frames: 480 }), &mut sink);
    // A 100 ms gap, then sound again.
    track.packet(packet(5_760, PacketData::Samples(&loud)), &mut sink);
    sink.assert_contiguous(start());
    assert_eq!(sink.samples.len(), 2 * (5_760 + 480));
    assert!(sink.samples[..960].iter().all(|&s| (s - 0.5).abs() < f32::EPSILON));
    assert!(sink.samples[960..2 * 5_760].iter().all(|&s| s == 0.0));
    assert!(sink.samples[2 * 5_760..].iter().all(|&s| (s - 0.5).abs() < f32::EPSILON));
    assert_eq!(track.stats().gap_frames, 5_760 - 960);
}

#[test]
fn a_restart_on_a_new_device_continues_the_track_without_a_jump() {
    let mut track =
        TrackAssembler::new(AudioTrackKind::Microphone, SourceFormat::FLOAT_STEREO_48K, start())
            .unwrap();
    let mut sink = Collect::default();
    let half_second: Vec<u8> =
        vec![0.25_f32; 48_000].iter().flat_map(|s| s.to_le_bytes()).collect();
    let data = PacketData::Samples(&half_second);
    track.packet(Packet { time: start(), data, discontinuity: false }, &mut sink);
    // The device is lost for 300 ms; a 16 kHz mono device takes over.
    let mono16 = SourceFormat { rate: 16_000, channels: 1, kind: SampleKind::I16 };
    track.restart(mono16).unwrap();
    let resumed = stamp(48_000, 24_000 + 14_400);
    let quiet: Vec<u8> = [8_192_i16; 8_000].iter().flat_map(|s| s.to_le_bytes()).collect();
    let data = PacketData::Samples(&quiet);
    track.packet(Packet { time: resumed, data, discontinuity: false }, &mut sink);
    sink.assert_contiguous(start());
    // 0.5 s of the first device, 0.3 s of silence, 0.5 s of the second minus its kernel delay.
    let frames = sink.samples.len() / 2;
    assert!((62_300..62_400).contains(&frames), "{frames}");
    let tail = &sink.samples[2 * 50_000..];
    assert!(tail.iter().all(|&s| (s - 0.25).abs() < 1e-3), "the second device's level");
}
