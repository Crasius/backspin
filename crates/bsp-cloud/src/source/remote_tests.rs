//! The stream against the target in memory: what a first frame and a seek fetch, the whole clip,
//! the replaced object, the lost connection, the lanes, the read-ahead's rate beside a game, the
//! map of held blocks, the fetch threads' placement and a recording's layout object.
//!
//! No test waits a time: a request is held at the target's gate until the test lets it go, a
//! test waits for what the stream shows (`Stream::wait_for`), and "nothing more is fetched" is
//! said once every lane rests (`fetch`, Resting lanes). The rate beside a game runs on a manual
//! clock the test moves.

use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bsp_media::test_support::record;
use bsp_media::{ByteSource, Mp4File};
use bsp_model::time::{Clock, ManualClock, QpcClock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::{Bitrate, ByteSize};
use bsp_testkit::Watchdog;

use super::test_target::{
    BLOCK, Slow, TestDir, copy_of, env, env_with_lanes, open, video_ranges, write_long_clip,
};
use super::{Cache, StreamState, fetch_layout, layout_object, layout_to_store};
use crate::target::fake::{FakeTarget, ROOT};
use crate::target::{Problem, Target, TargetTraits};

const DEADLINE: Duration = Duration::from_secs(120);
/// Fast enough that the read-ahead's rate holds no test back.
const FAST: Bitrate = Bitrate::from_mbps(4000);

struct Rig {
    dir: TestDir,
    /// The local file the object was made from.
    bytes: Vec<u8>,
    copy: crate::CloudCopy,
    slow: Arc<Slow<FakeTarget>>,
    target: Arc<dyn Target>,
    cache: Arc<Cache>,
}

impl Rig {
    /// A clip of `seconds` (a fragmented recording for 0) as the object `cs2/clip.mp4`.
    fn new(name: &str, seconds: usize) -> Self {
        let dir = TestDir::new(name);
        let path = dir.join("clip.mp4");
        if seconds == 0 {
            record(&path);
        } else {
            write_long_clip(&path, seconds);
        }
        let bytes = fs::read(&path).unwrap();
        let object = format!("{ROOT}/cs2/clip.mp4");
        let fake = FakeTarget::new();
        fake.put_object(&object, &bytes);
        let copy = copy_of(&object, &bytes);
        let slow = Arc::new(Slow::new(fake));
        let target: Arc<dyn Target> = Arc::clone(&slow) as Arc<dyn Target>;
        let cache = Cache::open(dir.join("cache"), ByteSize::from_gib(1), Arc::new(QpcClock));
        Self { dir, bytes, copy, slow, target, cache }
    }

    fn local(&self) -> Mp4File {
        Mp4File::open(&self.dir.join("clip.mp4")).unwrap()
    }

    fn slice(&self, (offset, len): (u64, u64)) -> &[u8] {
        let start = usize::try_from(offset).unwrap();
        &self.bytes[start..start + usize::try_from(len).unwrap()]
    }
}

fn read_all(source: &dyn ByteSource) -> Vec<u8> {
    let mut out = vec![0_u8; usize::try_from(source.len()).unwrap()];
    let mut got = 0;
    while got < out.len() {
        let read = source.read_at(u64::try_from(got).unwrap(), &mut out[got..]).unwrap();
        assert!(read > 0);
        got += read;
    }
    out
}

/// The blocks that hold the bytes `offset..offset + len`.
fn blocks_of((offset, len): (u64, u64)) -> std::ops::RangeInclusive<u64> {
    offset / BLOCK..=(offset + len - 1) / BLOCK
}

#[test]
fn the_first_frame_shows_after_the_index_and_one_block_and_a_seek_after_one_more() {
    let _watchdog = Watchdog::new("stream-first-frame", DEADLINE);
    let rig = Rig::new("first-frame", 120);
    let local = rig.local();
    assert!(local.duration() >= TimeSpan::from_secs(119), "a 2-minute clip");
    let first = video_ranges(&local, 0..1)[0];
    let index_blocks = first.0.div_ceil(BLOCK);
    let needed = *blocks_of(first).end() + 1;
    assert!(needed <= index_blocks + 1, "the index's blocks and one more: {needed}");

    // The gate lets exactly those requests through; the read-ahead's next one is held.
    rig.slow.allow(Some(needed));
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, env(None));
    let file = Mp4File::from_source(Box::new(source)).unwrap();
    let video = file.video_track().unwrap();
    let mut sample = Vec::new();
    file.read_sample(video, 0, &mut sample).unwrap();
    assert_eq!(sample, rig.slice(first), "the first frame's bytes");
    assert_eq!(rig.slow.reads(), needed, "the index and one block, no request more");
    let blocks = stream.stats().blocks;
    println!("first frame: {needed} requests ({index_blocks} for the index) of {blocks} blocks");

    // A seek to 1:30: the keyframe there. The read-ahead's request in flight is not dropped:
    // the one lane of this test ends it, then fetches the blocks that hold the frame, one
    // unless it crosses a boundary.
    let ticks = 2700 * bsp_media::test_support::fixture().frame_ticks();
    let keyframe = file.keyframe_at_or_before(video, ticks).unwrap();
    assert_eq!(keyframe, 2700, "a keyframe every second");
    let target = video_ranges(&local, keyframe..keyframe + 1)[0];
    let blocks = blocks_of(target);
    let needed_for_seek = blocks.end() - blocks.start() + 1;
    assert!(needed_for_seek <= 2);
    let before = rig.slow.reads();
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| {
            let mut sample = Vec::new();
            file.read_sample(video, keyframe, &mut sample).unwrap();
            sample
        });
        stream.wait_for(|seen| seen.state == StreamState::Buffering);
        rig.slow.allow(Some(needed_for_seek + 1));
        assert_eq!(reader.join().unwrap(), rig.slice(target), "the seek's frame");
    });
    assert_eq!(rig.slow.reads() - before, needed_for_seek + 1, "one block more for the seek");
    assert_eq!(rig.slow.hang_ups(), 0, "a seek drops no request");
    assert_eq!(stream.state(), StreamState::Ready);
    rig.slow.allow(None);
}

/// Regression: a seek lagged until it was buffered. One read of the app's buffer covers several
/// blocks; they are fetched side by side, not one after another, and the window behind them fills
/// at the line's speed.
#[test]
fn the_blocks_of_one_read_are_fetched_side_by_side_and_the_window_fills_behind_them() {
    let _watchdog = Watchdog::new("stream-lanes", DEADLINE);
    let rig = Rig::new("lanes", 120);
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, env_with_lanes(5));
    let far = source.len() / BLOCK / 2;
    let mut buffer = vec![0_u8; usize::try_from(4 * BLOCK).unwrap()];
    // No request is answered until the read's four blocks are asked for at once: side by
    // side whatever the machine's load, where a time bound would fail on a busy one.
    rig.slow.allow(Some(0));
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| {
            let mut got = 0;
            while got < buffer.len() {
                let offset = far * BLOCK + u64::try_from(got).unwrap();
                got += source.read_at(offset, &mut buffer[got..]).unwrap();
            }
        });
        stream.wait_for(|seen| seen.stats.most_at_once >= 4);
        rig.slow.allow(None);
        reader.join().unwrap();
    });
    assert_eq!(buffer, rig.slice((far * BLOCK, 4 * BLOCK)), "the four blocks' bytes");
    assert_eq!(rig.slow.hang_ups(), 0);
    // The window: the four blocks ahead of the last read, on the lanes the read-ahead may take.
    let stats = stream.wait_for(|seen| seen.stats.held >= 4 + 4).stats;
    assert!(stats.read_ahead >= 4 * BLOCK, "{stats:?}");
    assert!(stats.lane_rate > 0, "a lane's rate is measured");
}

#[test]
fn the_map_of_held_blocks_is_handed_out_when_it_changed_and_ends_with_the_stream() {
    let _watchdog = Watchdog::new("stream-map", DEADLINE);
    let rig = Rig::new("map", 60);
    let mut setup = env(None);
    setup.setup.ahead = 0;
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, setup);
    let first = stream.map_after(0).expect("the first ask answers at once");
    assert_eq!((first.len, first.block), (source.len(), BLOCK));
    assert!(first.bits.iter().all(|byte| *byte == 0), "nothing is held yet");
    let bytes = usize::try_from(source.len().div_ceil(BLOCK).div_ceil(8)).unwrap();
    assert_eq!(first.bits.len(), bytes);
    // A read far in: its block is in the next map, and only its block.
    let block = source.len() / BLOCK - 2;
    std::thread::scope(|scope| {
        let (asker, seen) = (stream.clone(), first.version);
        let waiting = scope.spawn(move || asker.map_after(seen));
        source.read_at(block * BLOCK, &mut [0_u8; 16]).unwrap();
        let next = waiting.join().unwrap().expect("the map changed");
        assert_ne!(next.version, first.version);
        let held: Vec<usize> = (0..next.bits.len() * 8)
            .filter(|at| next.bits[at / 8] & (1 << (at % 8)) != 0)
            .collect();
        assert_eq!(held, [usize::try_from(block).unwrap()]);
        // Nothing changes: the ask waits, and the close ends it.
        let (asker, seen) = (stream.clone(), next.version);
        let waiting = scope.spawn(move || asker.map_after(seen));
        stream.close();
        assert_eq!(waiting.join().unwrap(), None, "the stream closed");
    });
}

/// Regression: parts seen five seconds ago buffered again, and the read-ahead was far too short for
/// the line. The whole clip comes behind the first read, a part that was fetched is read from the
/// disk, and the disk is free again when the clip closes.
#[test]
fn the_whole_clip_is_fetched_behind_the_first_read_and_what_is_held_is_never_fetched_again() {
    let _watchdog = Watchdog::new("stream-whole", DEADLINE);
    let rig = Rig::new("whole", 120);
    let mut env = env_with_lanes(5);
    env.setup.whole = true;
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, env);
    let blocks = stream.stats().blocks;
    let far = blocks / 2;
    let mut buffer = vec![0_u8; 100];
    // No request is answered until every lane has one in flight: the read's block and four
    // behind it side by side, whatever the machine's load.
    rig.slow.allow(Some(0));
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| source.read_at(far * BLOCK, &mut buffer).unwrap());
        stream.wait_for(|seen| seen.stats.most_at_once == 5);
        rig.slow.allow(None);
        reader.join().unwrap();
    });
    stream.wait_for(|seen| seen.stats.held == blocks);
    let requests = rig.slow.reads();
    assert_eq!(requests, blocks, "every block once: also the ones before the read");
    assert_eq!(rig.cache.size().as_bytes(), source.len());
    // Nothing flies any more: the map leaves no block out (`blocks`, In order).
    let map = stream.map_after(0).expect("the map");
    let shown: u32 = map.bits.iter().map(|byte| byte.count_ones()).sum();
    assert_eq!(u64::from(shown), blocks, "every held block shows once its front has landed");
    // Seeks into what is held: the start, the middle, the end.
    for at in [0, far, blocks - 1, 1, far - 1] {
        let read = source.read_at(at * BLOCK, &mut buffer).unwrap();
        assert_eq!(&buffer[..read], rig.slice((at * BLOCK, u64::try_from(read).unwrap())));
    }
    assert_eq!(rig.slow.reads(), requests, "what is held is read from the disk");
    assert_eq!(stream.state(), StreamState::Ready);
    // The source and every handle on its stream: the viewer closed the clip.
    drop((source, stream));
    rig.cache.wait_until_empty();
    assert_eq!(rig.cache.held(), []);
}

#[test]
fn a_replaced_object_ends_the_stream_for_good_and_takes_its_cache() {
    let _watchdog = Watchdog::new("stream-replaced", DEADLINE);
    let rig = Rig::new("replaced", 60);
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, env(None));
    let mut buf = [0_u8; 64];
    assert_eq!(source.read_at(0, &mut buf).unwrap(), 64);
    stream.wait_for(|seen| seen.stats.held == 5);

    // Another video under the same name: the copy's ETag no longer matches.
    let mut other = rig.bytes.clone();
    other.reverse();
    rig.slow.inner.put_object(&rig.copy.object, &other);
    let far = source.len() - 64;
    assert!(source.read_at(far, &mut buf).is_err(), "no byte of the other object");
    assert_eq!(stream.state(), StreamState::Replaced);
    assert!(stream.state().sentence().unwrap().contains("replaced"));
    assert!(source.read_at(0, &mut buf).is_err(), "nor a block fetched before: no mixed picture");
    assert_eq!(rig.cache.size().as_bytes(), 0, "the blocks of the object that was are gone");
    stream.try_again();
    assert_eq!(stream.state(), StreamState::Replaced, "trying again does not bring it back");
    assert!(source.read_at(0, &mut buf).is_err());
    drop(source);

    // A new view of the same copy fails the same way and holds nothing.
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, env(None));
    assert!(source.read_at(0, &mut buf).is_err());
    assert_eq!(stream.state(), StreamState::Replaced);
    assert_eq!(rig.cache.size().as_bytes(), 0);
}

#[test]
fn a_lost_connection_buffers_then_says_so_and_try_again_resumes() {
    let _watchdog = Watchdog::new("stream-lost", DEADLINE);
    let rig = Rig::new("lost", 60);
    let setup = env(None);
    let patience = setup.setup.patience;
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, setup);
    let mut buf = [0_u8; 64];
    source.read_at(0, &mut buf).unwrap();
    stream.wait_for(|seen| seen.stats.held == 5);

    rig.slow.fail_reads(Some(Problem::Unreachable));
    let far = source.len() - 64;
    let started = QpcClock.now();
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| source.read_at(far, &mut [0_u8; 64]));
        stream.wait_for(|seen| seen.state == StreamState::Buffering);
        let failed = reader.join().unwrap();
        assert!(failed.is_err(), "the read ends once the patience is used up");
    });
    let waited = QpcClock.now().since(started);
    assert!(waited >= patience, "buffering for the patience first: {waited}");
    assert_eq!(stream.state(), StreamState::Lost);
    assert!(stream.state().can_try_again() && stream.detail().is_some());
    assert!(source.read_at(far, &mut buf).is_err(), "and fails at once while lost");
    assert_eq!(source.read_at(0, &mut buf).unwrap(), 64, "a block on the disk still reads");

    // The line is back and the user tries again: the same read succeeds.
    rig.slow.fail_reads(None);
    stream.try_again();
    assert_eq!(source.read_at(far, &mut buf).unwrap(), 64);
    assert_eq!(buf, rig.bytes[rig.bytes.len() - 64..]);
    assert_eq!(stream.state(), StreamState::Ready);

    // A failure that passes within the patience is never shown: the read just takes longer.
    let middle = source.len() / 2;
    rig.slow.fail_reads(Some(Problem::Busy));
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| source.read_at(middle, &mut [0_u8; 64]));
        stream.wait_for(|seen| seen.state == StreamState::Buffering);
        rig.slow.fail_reads(None);
        assert_eq!(reader.join().unwrap().unwrap(), 64);
    });
    assert_eq!(stream.state(), StreamState::Ready);
}

#[test]
fn a_target_that_refuses_or_lost_the_object_ends_the_stream_with_its_reason() {
    let _watchdog = Watchdog::new("stream-ended", DEADLINE);
    for (problem, state) in [
        (Problem::KeysRefused, StreamState::Refused),
        (Problem::NoBucket, StreamState::Refused),
        (Problem::Missing, StreamState::Gone),
    ] {
        let rig = Rig::new("ended", 20);
        rig.slow.fail_reads(Some(problem));
        let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, env(None));
        assert!(source.read_at(0, &mut [0_u8; 8]).is_err());
        assert_eq!(stream.state(), state);
        assert!(state.is_ended() && state.sentence().is_some());
    }
    // A copy that is not verified, or a target that cannot serve ranges, opens no stream.
    let rig = Rig::new("unplayable", 20);
    let path = std::path::PathBuf::from("clip.mp4");
    let open_with = |copy: &crate::CloudCopy| {
        let clip = bsp_model::ids::ClipId::from_u128(1);
        let clip = super::StreamedClip { clip, copy, path: &path, bitrate: FAST };
        super::RemoteSource::open(Arc::clone(&rig.target), &rig.cache, &clip, env(None))
            .map(|_| ())
            .map_err(|error| error.kind())
    };
    let unverified = crate::CloudCopy { verified: false, ..rig.copy.clone() };
    assert_eq!(open_with(&unverified), Err(std::io::ErrorKind::InvalidInput));
    let traits = TargetTraits { reads_ranges: false, ..rig.target.traits() };
    rig.slow.inner.set_traits(traits);
    assert_eq!(open_with(&rig.copy), Err(std::io::ErrorKind::InvalidInput));
}

/// The read-ahead beside a game, on a manual clock: three seconds of it bring three seconds
/// of the allowed rate, to within the one block that may start at the last moment, whatever the
/// machine's load (it failed twice under a loaded gate while it ran on the real clock).
#[test]
fn while_a_game_runs_the_read_ahead_takes_one_lane_and_one_and_a_half_times_the_bitrate() {
    let _watchdog = Watchdog::new("stream-rate", DEADLINE);
    let rig = Rig::new("rate", 120);
    // 4 Mbit/s: the read-ahead may take 750,000 bytes a second.
    let bitrate = Bitrate::from_mbps(4);
    let allowed: u64 = 750_000;
    let clock = ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(0));
    let mut setup = env_with_lanes(4);
    setup.clock = Arc::new(clock.clone());
    setup.game = Arc::new(|| true);
    setup.setup.ahead = 1 << 30;
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), bitrate, setup);
    source.read_at(0, &mut [0_u8; 8]).unwrap();
    stream.wait_at_rest();
    for _ in 0..300 {
        clock.advance(TimeSpan::from_millis(10));
        stream.nudge();
        stream.wait_at_rest();
    }
    let stats = stream.stats();
    let expected = allowed * 3;
    println!("read-ahead: {} bytes in 3 s of {expected} allowed", stats.read_ahead);
    assert!(stats.read_ahead.abs_diff(expected) <= BLOCK, "{stats:?}");
    assert!(stats.held < stats.blocks, "the clip is not there yet");
    // One lane reads ahead beside a game; the block the reader waited for took one more.
    assert!(stats.most_at_once <= 2, "{stats:?}");
}

#[test]
fn the_fetch_thread_is_placed_at_its_start_and_before_every_block() {
    let _watchdog = Watchdog::new("stream-placement", DEADLINE);
    let rig = Rig::new("placement", 20);
    let calls = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&calls);
    let placement: super::Placement = Arc::new(move || {
        assert_eq!(std::thread::current().name(), Some("cloud-fetch"));
        counted.fetch_add(1, Ordering::SeqCst);
    });
    let (source, stream) =
        open(&rig.target, &rig.cache, (1, &rig.copy), FAST, env(Some(placement)));
    read_all(&source);
    assert_eq!(calls.load(Ordering::SeqCst), stream.stats().blocks + 1);
}

#[test]
fn a_recording_opens_from_its_layout_object_without_a_request_for_the_video() {
    let _watchdog = Watchdog::new("stream-layout", DEADLINE);
    let rig = Rig::new("layout", 0);
    let local = rig.local();
    assert!(local.is_fragmented());
    assert_eq!(fetch_layout(rig.target.as_ref(), &rig.copy).unwrap(), None, "none stored yet");

    // The uploader's half: the walk of the local file, bound to the copy, beside the video.
    let stored = layout_to_store(&rig.dir.join("clip.mp4"), &rig.copy).unwrap();
    let name = layout_object(&rig.copy).unwrap();
    assert_eq!(name, format!("{ROOT}/cs2/clip.bsplayout"));
    rig.slow.inner.put_object(&name, &stored);
    let layout = fetch_layout(rig.target.as_ref(), &rig.copy).unwrap().expect("the stored layout");

    let mut setup = env(None);
    setup.setup.block = 16 << 10;
    setup.setup.ahead = 0;
    let before = rig.slow.reads();
    let (source, _stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, setup);
    let file = Mp4File::from_layout(Box::new(source), &layout).unwrap();
    assert_eq!(rig.slow.reads(), before, "the open read nothing of the video");
    let video = file.video_track().unwrap();
    let last = file.samples(video).len() - 1;
    let all = 0..last + 1;
    assert_eq!(video_ranges(&file, all.clone()), video_ranges(&local, all), "equal to the walk");
    // A frame of the last fragment is reached through the layout's offsets.
    let mut sample = Vec::new();
    file.read_sample(video, last, &mut sample).unwrap();
    assert_eq!(sample, rig.slice(video_ranges(&local, last..last + 1)[0]));
    assert!(rig.slow.reads() - before <= 2, "the blocks of that frame only");

    // The layout of an earlier upload of the clip is not this copy's: the recording then
    // opens by its walk.
    let earlier = crate::CloudCopy { etag: "\"0123\"".to_owned(), ..rig.copy.clone() };
    let stale = layout_to_store(&rig.dir.join("clip.mp4"), &earlier).unwrap();
    rig.slow.inner.put_object(&name, &stale);
    assert_eq!(fetch_layout(rig.target.as_ref(), &rig.copy).unwrap(), None);
    rig.slow.inner.put_object(&name, b"not a layout");
    assert_eq!(fetch_layout(rig.target.as_ref(), &rig.copy).unwrap(), None);
}

/// The add-on's read-ahead pipe: a read ahead past the window gets its bytes, drops no fetch, moves
/// no read position and is no buffering.
#[test]
fn a_read_ahead_past_the_window_is_served_without_taking_a_fetch_away() {
    let _watchdog = Watchdog::new("stream-read-ahead", DEADLINE);
    let rig = Rig::new("read-ahead", 60);
    let (source, stream) = open(&rig.target, &rig.cache, (3, &rig.copy), FAST, env(None));
    let far = source.len() / BLOCK - 1;
    assert!(far > 4, "past the test's window of four blocks: {far}");
    let mut buffer = vec![0_u8; 100];
    let read = source.read_ahead_at(far * BLOCK, &mut buffer).unwrap();
    assert_eq!(&buffer[..read], rig.slice((far * BLOCK, u64::try_from(read).unwrap())));
    assert_eq!(rig.slow.hang_ups(), 0, "no fetch was dropped for it");
    assert_eq!(stream.state(), StreamState::Ready, "a read ahead is no buffering");
    // The read position stayed at the start: a wanted read there needs no seek.
    let read = source.read_at(0, &mut buffer).unwrap();
    assert_eq!(&buffer[..read], rig.slice((0, u64::try_from(read).unwrap())));
    assert_eq!(rig.slow.hang_ups(), 0);
}

/// A lane that fetched the clip's start at the open raced the first read (on a
/// busy machine a preview's stream held three blocks more than its pieces, and the test below
/// waited for a count that had passed). A stream sends nothing before its first read.
#[test]
fn a_stream_sends_no_request_before_its_first_read() {
    let _watchdog = Watchdog::new("stream-idle", DEADLINE);
    let rig = Rig::new("idle", 20);
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, env_with_lanes(5));
    let rested = stream.wait_at_rest().stats;
    assert_eq!((rested.requests, rested.held), (0, 0));
    source.read_at(0, &mut [0_u8; 8]).unwrap();
    stream.wait_for(|seen| seen.stats.held == 5);
}

/// The hover preview (the highlights of a cloud clip on hover): a preview's
/// stream fetches the piece it reads and a little ahead of it, piece after piece, never the
/// clip whole; the viewer's stream that opens on the same clip then fetches only the rest.
#[test]
fn a_previews_stream_fetches_near_its_reads_and_the_viewers_stream_takes_its_blocks_over() {
    let _watchdog = Watchdog::new("stream-near", DEADLINE);
    let rig = Rig::new("near", 120);
    let mut near = env_with_lanes(5);
    near.setup = super::StreamSetup {
        ahead: 2 * BLOCK,
        ahead_span: TimeSpan::ZERO,
        ahead_most: u64::MAX,
        ..near.setup
    };
    assert!(!super::StreamSetup::near().whole, "a preview never fetches the clip whole");
    let (preview, previewed) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, near);
    let blocks = previewed.stats().blocks;
    let mut buffer = [0_u8; 64];
    // Two pieces: each brings its block and the two ahead of it.
    for (piece, held) in [(blocks / 2, 3), (blocks / 2 + 8, 6)] {
        preview.read_at(piece * BLOCK, &mut buffer).unwrap();
        previewed.wait_for(|seen| seen.stats.held == held);
    }
    let rested = previewed.wait_at_rest().stats;
    assert_eq!((rested.held, rig.slow.reads()), (6, 6), "and nothing of the rest");

    // The user clicks the tile: the viewer's stream opens while the preview's still stands.
    let mut whole = env_with_lanes(5);
    whole.setup.whole = true;
    let (full, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, whole);
    assert_eq!(stream.stats().held, 6, "it starts with the preview's blocks");
    drop((preview, previewed));
    full.read_at(0, &mut buffer).unwrap();
    stream.wait_for(|seen| seen.stats.held == blocks);
    assert_eq!(rig.slow.reads(), blocks, "no block of the preview was fetched again");
}

/// Regression: a storage refused a clip after one request a block. The same clip fetched whole from
/// a read in its middle, a request a block and then in runs of up to 16 blocks: every byte once, in
/// a quarter of the requests or fewer.
#[test]
fn the_whole_clip_comes_in_runs_of_blocks_with_a_fraction_of_the_requests() {
    let _watchdog = Watchdog::new("stream-runs", DEADLINE);
    let mut seen = Vec::new();
    for run in [BLOCK, 16 * BLOCK] {
        let rig = Rig::new("runs", 120);
        let mut env = env_with_lanes(5);
        env.setup.whole = true;
        env.setup.run = run;
        let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, env);
        let blocks = stream.stats().blocks;
        source.read_at(blocks / 2 * BLOCK, &mut [0_u8; 100]).unwrap();
        let stats = stream.wait_for(|seen| seen.stats.held == blocks).stats;
        assert_eq!(stats.requests, rig.slow.reads());
        assert_eq!(stats.fetched, source.len(), "every byte once");
        assert_eq!(read_all(&source), rig.bytes, "and the clip's bytes");
        assert_eq!(rig.slow.reads(), stats.requests, "read from the disk");
        println!("{blocks} blocks, runs of up to {}: {} requests", run / BLOCK, stats.requests);
        seen.push((stats.requests, blocks));
    }
    let [(single, blocks), (runs, _)] = seen[..] else { panic!("two runs") };
    assert_eq!(single, blocks, "a request a block before");
    assert!(runs * 4 <= blocks, "{runs} requests for {blocks} blocks");
}

/// Regression: 40 refused requests in 13 s. A stream the storage refused
/// asks again only when the user says "Try again", with one request a click whatever the
/// lanes; the first answer that is served lets every lane fetch again.
#[test]
fn a_refused_stream_asks_once_a_try_again_and_fetches_on_every_lane_once_it_is_served() {
    let _watchdog = Watchdog::new("stream-refused", DEADLINE);
    let rig = Rig::new("refused", 120);
    let mut env = env_with_lanes(5);
    env.setup.whole = true;
    rig.slow.fail_reads(Some(Problem::KeysRefused));
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, env);
    assert!(source.read_at(0, &mut [0_u8; 8]).is_err());
    assert_eq!(stream.state(), StreamState::Refused);
    // The lanes that asked with the first read.
    let first = stream.wait_at_rest().stats.requests;
    assert!(first <= 5, "the first read's lanes: {first}");
    for click in 1..=3 {
        stream.try_again();
        // The try's request, then every lane at rest: nothing more will be asked.
        let seen = stream.wait_for(|seen| seen.stats.requests >= first + click && seen.at_rest());
        assert_eq!(seen.stats.requests, first + click, "click {click}: one request");
        assert_eq!(seen.state, StreamState::Refused);
    }
    rig.slow.fail_reads(None);
    stream.try_again();
    assert_eq!(source.read_at(0, &mut [0_u8; 8]).unwrap(), 8);
    let stats = stream.wait_for(|seen| seen.stats.held == seen.stats.blocks).stats;
    assert!(stats.most_at_once >= 4, "{stats:?}");
    assert_eq!(stream.state(), StreamState::Ready);
}
