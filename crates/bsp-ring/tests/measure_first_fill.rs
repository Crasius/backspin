//! The numbers of rule `pipeline`, PL-07, for the ring's index: the longest push, the mean push
//! and the allocations of the first fill of a ring as long as a match, and how long a clip of 30
//! seconds and one of the whole match hold the ring's lock. Its own test binary, because it
//! installs the counting allocator as the global allocator.

use std::time::{Duration, Instant};

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{HNS_PER_SEC, TimeSpan, Timestamp};
use bsp_model::units::ByteSize;
use bsp_ring::{FrameKind, ReplayRing, RingStats};
use bsp_testkit::{CountingAllocator, count_allocations};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// The first fill of a ring as long as a match: 75 min of 240 fps video with one-second
/// GOPs and three audio tracks of 1024 samples a packet, with payloads so small that a push is
/// the index's work. One timed push at a time; the longest of them and their sum.
#[expect(
    clippy::disallowed_methods,
    reason = "the test thread times its own pushes: a measurement, no clock of the pipeline"
)]
fn fill_a_match(ring: &mut ReplayRing, seconds: i64) -> (Duration, Duration) {
    let (video, sound) = ([0x5a_u8; 64], [0x5a_u8; 16]);
    let (mut longest, mut sum) = (Duration::ZERO, Duration::ZERO);
    let mut timed = |push: &mut dyn FnMut()| {
        let start = Instant::now();
        push();
        let took = start.elapsed();
        longest = longest.max(took);
        sum += took;
    };
    let mut packet = 0_i64;
    for frame in 0..seconds * 240 {
        let pts = Timestamp::from_hns(frame * HNS_PER_SEC / 240);
        let kind = if frame % 240 == 0 { FrameKind::Key } else { FrameKind::Delta };
        timed(&mut || ring.push_video(pts, kind, &video));
        loop {
            let apts = Timestamp::from_hns(packet * 1024 * HNS_PER_SEC / 48_000);
            if apts > pts {
                break;
            }
            for track in AudioTrackKind::ALL {
                timed(&mut || ring.push_audio(track, apts, &sound));
            }
            packet += 1;
        }
    }
    (longest, sum)
}

/// How long the ring is borrowed for a clip of its last `seconds`, the median of nine.
#[expect(
    clippy::disallowed_methods,
    reason = "the test thread times its own cuts: a measurement, no clock of the pipeline"
)]
fn cut(ring: &mut ReplayRing, seconds: i64) -> Duration {
    let end = Timestamp::from_hns(75 * 60 * HNS_PER_SEC);
    let mut took: Vec<Duration> = (0..9)
        .map(|_| {
            let start = Instant::now();
            let clip = ring.snapshot(end - TimeSpan::from_secs(seconds), end, end);
            let took = start.elapsed();
            assert!(clip.is_some(), "the ring holds its last {seconds} s");
            took
        })
        .collect();
    took.sort_unstable();
    took.get(4).copied().unwrap_or_default()
}

/// Run it before and after a
/// change to the index and compare what it prints.
#[test]
#[ignore = "measure: fills a 75 min ring twice and prints the longest push and the allocations"]
fn measure_the_first_fill_of_a_match_long_ring() {
    for run in 0..2 {
        let mut ring = ReplayRing::new(ByteSize::from_mib(512), TimeSpan::from_secs(75 * 60));
        let ((longest, sum), allocations) = count_allocations(|| fill_a_match(&mut ring, 75 * 60));
        let RingStats { blocks_allocated, video_packets, audio_packets, .. } = ring.stats();
        let mean = sum / u32::try_from(video_packets + audio_packets).unwrap_or(u32::MAX);
        println!("run {run}: longest push {longest:?}, mean {mean:?}, allocations {allocations}");
        println!(
            "  a clip of 30 s {:?}, of 75 min {:?}",
            cut(&mut ring, 30),
            cut(&mut ring, 4_500)
        );
        println!("  {blocks_allocated} blocks, {video_packets} video, {audio_packets} audio");
    }
}
