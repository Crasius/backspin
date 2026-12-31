//! The numbers of rule `pipeline`, PL-07, for the ring's index: the longest push, the mean push
//! and the allocations of the first fill of a ring as long as a match, and how long a clip of 30
//! seconds and one of the whole match hold the ring's lock, both for tiny packets in RAM and for
//! a real stream's in the blocks of a ring file. Its own test binary, because it installs the
//! counting allocator as the global allocator.

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{HNS_PER_SEC, ManualClock, TimeSpan, Timestamp};
use bsp_model::units::ByteSize;
use bsp_ring::{FrameKind, RamLimit, ReplayRing, RingStats, SlotStore};
use bsp_testkit::{CountingAllocator, count_allocations};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// The end of a match of 75 minutes.
const MATCH_END: Timestamp = Timestamp::from_hns(75 * 60 * HNS_PER_SEC);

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

/// How long the ring is borrowed for a clip of `seconds` up to `end`, the median of nine.
#[expect(
    clippy::disallowed_methods,
    reason = "the test thread times its own cuts: a measurement, no clock of the pipeline"
)]
fn cut(ring: &mut ReplayRing, end: Timestamp, seconds: i64) -> Duration {
    let mut took: Vec<Duration> = (0..9)
        .map(|_| {
            let start = Instant::now();
            let clip = ring.snapshot(end - TimeSpan::from_secs(seconds), end, end);
            let took = start.elapsed();
            assert!(clip.is_ok(), "the ring holds {seconds} s up to {end:?}");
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
            cut(&mut ring, MATCH_END, 30),
            cut(&mut ring, MATCH_END, 4_500)
        );
        println!("  {blocks_allocated} blocks, {video_packets} video, {audio_packets} audio");
    }
}

/// A ring file that keeps nothing: a cut reads none of it.
struct Nowhere;

impl SlotStore for Nowhere {
    fn write(&self, _slot: u32, _bytes: &[u8]) -> io::Result<()> {
        Ok(())
    }

    fn read(&self, _slot: u32, _buf: &mut [u8]) -> io::Result<()> {
        Err(io::Error::other("a cut reads no block"))
    }
}

/// The ring of a match on a drive as `bsp-engine` makes it (`ring::spill`): 75 min of 1440p at
/// 144 fps and 50 Mbit/s with three tracks at 192 kbit/s, 24 GB in blocks of 4 MiB. Prints how long
/// clips that end now and in the middle hold the lock; run it a few times.
#[test]
#[ignore = "measure: pushes 24 GB through a ring in SSD mode and prints how long a cut holds it"]
fn measure_a_cut_from_a_match_on_a_drive() {
    let (fps, seconds) = (144, 75 * 60);
    let frame_len = 50_000_000 / 8 / fps;
    let key = vec![0x5a_u8; usize::try_from(frame_len * 8).unwrap_or_default()];
    let (delta, sound) = (key.get(..key.len() / 10).unwrap_or_default(), [0x5a_u8; 512]);
    let layout = (ByteSize::from_mib(4), RamLimit::new(ByteSize::from_mib(256)));
    let span = TimeSpan::from_secs(seconds);
    let (mut ring, worker) =
        ReplayRing::with_spill(ByteSize::from_gib(32), span, Arc::new(Nowhere), layout);
    let clock = ManualClock::default();
    let mut packet = 0_i64;
    for frame in 0..seconds * fps {
        let pts = Timestamp::from_hns(frame * HNS_PER_SEC / fps);
        if frame % fps == 0 {
            ring.push_video(pts, FrameKind::Key, &key);
        } else {
            ring.push_video(pts, FrameKind::Delta, delta);
        }
        while Timestamp::from_hns(packet * 1024 * HNS_PER_SEC / 48_000) <= pts {
            let at = Timestamp::from_hns(packet * 1024 * HNS_PER_SEC / 48_000);
            for track in AudioTrackKind::ALL {
                ring.push_audio(track, at, &sound);
            }
            packet += 1;
        }
        while worker.try_step(&clock, |_, _| {}) {}
    }
    let RingStats { blocks_spilled, video_packets, audio_packets, .. } = ring.stats();
    println!("{blocks_spilled} blocks on the drive, {video_packets} video, {audio_packets} audio");
    let middle = Timestamp::from_hns(MATCH_END.as_hns() * 2 / 3);
    for (what, end) in [("now", MATCH_END), ("in the middle", middle)] {
        let long = if end == MATCH_END { seconds } else { seconds / 2 };
        println!(
            "a clip that ends {what}: of 30 s {:?}, of {} min {:?}",
            cut(&mut ring, end, 30),
            long / 60,
            cut(&mut ring, end, long)
        );
    }
}
