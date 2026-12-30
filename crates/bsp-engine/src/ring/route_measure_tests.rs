//! What a packet's way from the encoder into the ring and a recording costs the video thread:
//! `cargo test --release -p bsp-engine --lib measure_a_packets_way -- --ignored --nocapture`.

use std::time::{Duration, Instant};

use bsp_media::test_support::nal_fixture;
use bsp_model::time::{HNS_PER_SEC, TimeSpan};
use bsp_model::units::ByteSize;

use super::*;
use crate::recording::feed::feed;

/// The frames a second and the packets timed for each kind.
const FPS: i64 = 144;
const PACKETS: i64 = 20 * FPS;

/// A frame of `len` bytes as an encoder writes it: one unit behind a start code, with `first` as its
/// first byte and noise behind it that holds no start code.
fn frame(first: u8, len: usize) -> Vec<u8> {
    let mut frame = vec![0, 0, 0, 1, first];
    let mut state = 0x2545_F491_u32;
    while frame.len() < len {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let byte = state.to_be_bytes()[0];
        frame.push(if byte == 0 && frame.last() == Some(&0) { 0xFF } else { byte });
    }
    frame
}

/// The mean time of a packet in microseconds.
#[expect(clippy::disallowed_methods, reason = "the test thread times its own calls")]
fn way(codec: VideoCodec, frame: &[u8], is_recording: bool) -> f64 {
    let ring = SharedRing::new(ByteSize::from_mib(512), TimeSpan::from_secs(30));
    let mut route = VideoRoute::new(Arc::new(ring), Arc::default());
    if codec != VideoCodec::Av1 {
        route.opened(nal_fixture(codec).video);
    }
    let (producer, mut consumer) = feed(1 << 20);
    if is_recording {
        route.attach(producer);
    }
    let (mut took, mut buf) = (Duration::ZERO, Vec::new());
    for n in 0..PACKETS {
        let start = Instant::now();
        route.packet(Timestamp::from_hns(n * HNS_PER_SEC / FPS), n % FPS == 0, frame);
        took += start.elapsed();
        while consumer.next(&mut buf, |_| ()).is_some() {}
    }
    took.as_secs_f64() * 1e6 / f64::from(i32::try_from(PACKETS).unwrap())
}

#[test]
#[ignore = "measure: a packet's way into the ring and a recording, release mode"]
fn measure_a_packets_way_into_the_ring_and_a_recording() {
    let codecs = [(VideoCodec::Av1, 0x32), (VideoCodec::Hevc, 0x02), (VideoCodec::H264, 0x41)];
    for (round, mbps) in [(0, 50), (0, 100), (1, 50), (1, 100), (2, 50), (2, 100)] {
        for (codec, first) in codecs {
            let frame = frame(first, mbps * 1_000_000 / 8 / 144);
            let [ring, both] = [false, true].map(|recorded| way(codec, &frame, recorded));
            println!(
                "round {round}, {codec:?}, {mbps} Mbit/s: {ring:.1} us, {both:.1} with a recording"
            );
        }
    }
}
