//! The stream against the target in memory, read as the app reads it: what a first frame and a seek
//! fetch, the whole clip, a block of a run that is still on its way, a slow line's sign of life, a
//! clip larger than the budget, the replaced object, the lost connection, the lanes, the maps, the
//! fetch threads' placement and a recording's layout object.
//!
//! No test waits a time: a request is held at the target's gate until the test lets it go, a
//! test waits for what the stream shows (`Stream::wait_for`), and "nothing more is fetched" is
//! said once every lane rests (`fetch`, Resting lanes). The streams run on a clock the test steps
//! (`StepClock`): the pauses between two tries, the patience and the rest between two maps pass in
//! the moment the test steps over them.

use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;

use bsp_media::held::{HeldMap, HeldState, Want};
use bsp_media::test_support::record;
use bsp_media::{ByteSource, Mp4File};
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_model::units::{Bitrate, ByteSize};

use super::test_target::{
    BLOCK, STRETCH, Slow, TestDir, copy_of, env, env_on, env_with_lanes, open, video_ranges,
    write_long_clip,
};
use super::{
    Cache, Ended, HeldParts, Stream, StreamEnv, StreamedClip, fetch_layout, layout_object,
    layout_to_store,
};
use crate::target::fake::{FakeTarget, ROOT};
use crate::target::{ByteRange, Problem, Sink, Target, TargetTraits};
use crate::wait::StepClock;

/// Fast enough that the read-ahead's rate holds no test back.
const FAST: Bitrate = Bitrate::from_mbps(4000);

struct Rig {
    /// The local file the object was made from.
    bytes: Vec<u8>,
    copy: crate::CloudCopy,
    slow: Arc<Slow<FakeTarget>>,
    target: Arc<dyn Target>,
    cache: Arc<Cache>,
    dir: TestDir,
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
        let cache = Cache::open(dir.join("cache"), ByteSize::from_gib(1));
        Self { bytes, copy, slow, target, cache, dir }
    }

    /// The clip as a stream alone: the test is its reader.
    fn stream(&self, env: StreamEnv) -> Stream {
        let clip = StreamedClip { clip: ClipId::from_u128(1), copy: &self.copy, bitrate: FAST };
        Stream::open(Arc::clone(&self.target), &self.cache, &clip, env).unwrap()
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
    let rig = Rig::new("first-frame", 120);
    let local = rig.local();
    assert!(local.duration() >= TimeSpan::from_secs(119), "a 2-minute clip");
    let first = video_ranges(&local, 0..1)[0];
    let index_blocks = first.0.div_ceil(BLOCK);
    let needed = *blocks_of(first).end() + 1;
    assert!(needed <= index_blocks + 1, "the index's blocks and one more: {needed}");

    // The gate lets exactly those requests through; the read-ahead's next one is held.
    rig.slow.allow(Some(needed));
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env(None));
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
        stream.wait_for(|seen| seen.is_awaited);
        rig.slow.allow(Some(needed_for_seek + 1));
        assert_eq!(reader.join().unwrap(), rig.slice(target), "the seek's frame");
    });
    assert_eq!(rig.slow.reads() - before, needed_for_seek + 1, "one block more for the seek");
    assert_eq!(rig.slow.hang_ups(), 0, "a seek drops no request");
    assert_eq!(stream.ended(), None);
    rig.slow.allow(None);
}

/// Regression: a seek lagged until it was buffered. One read of the app's buffer covers several
/// blocks; they are fetched side by side, not one after another, and the window behind them fills
/// at the line's speed.
#[test]
fn the_blocks_of_one_read_are_fetched_side_by_side_and_the_window_fills_behind_them() {
    let rig = Rig::new("lanes", 120);
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env_with_lanes(5));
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

/// The blocks a map says are here.
fn held(map: &HeldMap) -> Vec<u64> {
    (0..map.len.div_ceil(map.piece)).filter(|block| map.holds(*block)).collect()
}

/// The maps of `stream` as they are handed out, and the end of it.
fn maps_of(stream: &Stream) -> (mpsc::Receiver<HeldMap>, std::thread::JoinHandle<Option<Ended>>) {
    maps_with(stream, || ())
}

/// The same with `taking`, what happens while each is taken.
fn maps_with(
    stream: &Stream,
    taking: impl Fn() + Send + 'static,
) -> (mpsc::Receiver<HeldMap>, std::thread::JoinHandle<Option<Ended>>) {
    let (sent, maps) = mpsc::channel();
    let stream = stream.clone();
    let told = move |map| {
        taking();
        sent.send(map).unwrap();
    };
    (maps, std::thread::spawn(move || stream.tell(&told)))
}

/// What a reader waits for is handed out at once, everything else a few times a second; a reader
/// whose map is an old one gets the one there is.
#[test]
fn a_map_comes_at_once_for_a_reader_that_waits_and_else_after_a_rest() {
    let rig = Rig::new("map", 60);
    let clock = StepClock::new();
    let mut env = env_on(&clock);
    env.setup.ahead = BLOCK;
    let stream = rig.stream(env);
    let (maps, telling) = maps_of(&stream);
    let first = maps.recv().unwrap();
    assert_eq!((first.len, first.piece, first.stretch), (stream.len(), BLOCK, STRETCH));
    assert!(held(&first).is_empty(), "nothing is here yet");

    // A wait far in: its block's map comes although the clock stands. The block behind it does not.
    let far = stream.len() / BLOCK - 3;
    // That one is held back until the first map is read, or it would be in it on a busy PC.
    rig.slow.allow(Some(1));
    stream.want(Want::Waits { offset: far * BLOCK + 7, len: 16 });
    let next = maps.recv().unwrap();
    assert_ne!(next.version, first.version);
    assert_eq!(held(&next), [far]);
    rig.slow.allow(None);
    stream.wait_for(|seen| seen.stats.held == 2 && seen.at_rest());
    assert!(maps.try_recv().is_err(), "nobody waits: it rests");
    clock.advance(TimeSpan::from_millis(150));
    let both = maps.recv().unwrap();
    assert_eq!(held(&both), [far, far + 1]);
    assert_eq!(both.shown, both.bits, "nothing flies any more");

    // A reader that lost a map waits for a block that is here.
    stream.want(Want::Waits { offset: far * BLOCK, len: 16 });
    assert_eq!(maps.recv().unwrap(), both);
    assert_eq!(rig.slow.reads(), 2);
    stream.close();
    assert_eq!(telling.join().unwrap(), None, "closed, not ended");
}

/// A reader has the first block of a run while the rest is still on the line.
#[test]
fn a_block_is_here_while_the_rest_of_its_run_is_on_the_line() {
    let rig = Rig::new("run", 120);
    let mut env = env(None);
    env.setup.run = 8 * BLOCK;
    env.setup.whole = true;
    rig.slow.drip(BLOCK);
    // The first block, and two of the first run behind the read.
    rig.slow.allow(Some(1));
    let stream = rig.stream(env);
    let (maps, _telling) = maps_of(&stream);
    stream.want(Want::Waits { offset: 0, len: 1 });
    stream.wait_for(|seen| seen.stats.requests == 2);
    // The reader comes to a block that this run brings, three behind the one it is at.
    stream.want(Want::Waits { offset: 2 * BLOCK, len: 1 });
    rig.slow.allow(Some(2));
    stream.wait_for(|seen| seen.stats.held == 3);
    let map = maps.iter().find(|map| map.holds(2)).unwrap();
    assert_eq!(held(&map), [0, 1, 2]);
    stream.close();
}

/// A line so slow that no block becomes whole: the maps go on, so the reader waits on. Each map takes
/// a second to hand out, which is part of the rest behind it.
#[test]
fn bytes_that_come_slowly_are_a_sign_of_life() {
    let rig = Rig::new("sign", 20);
    let clock = StepClock::new();
    rig.slow.drip(1000);
    rig.slow.allow(Some(0));
    let stream = rig.stream(env_on(&clock));
    let (maps, _telling) = maps_with(&stream, move || clock.advance(TimeSpan::from_secs(1)));
    let mut before = maps.recv().unwrap();
    stream.want(Want::Waits { offset: 0, len: 1 });
    for _ in 0..3 {
        rig.slow.allow(Some(1));
        let next = maps.recv().unwrap();
        assert_ne!(next.version, before.version);
        assert!(held(&next).is_empty(), "no block is whole");
        before = next;
    }
    stream.close();
}

/// A clip larger than the cache's budget: what the reader has left goes for what comes, and a part
/// it comes back to is brought again.
#[test]
fn a_clip_larger_than_the_budget_plays_through_a_window() {
    let rig = Rig::new("budget", 120);
    rig.cache.set_budget(ByteSize::from_bytes(4 * STRETCH));
    let mut env = env_with_lanes(4);
    env.setup.whole = true;
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env);
    assert!(stream.stats().blocks > 24, "{:?}", stream.stats());
    for _ in 0..2 {
        assert!(read_all(&source) == rig.bytes, "every byte, twice");
    }
    assert!(rig.cache.size().as_bytes() <= 4 * STRETCH);
    // Somebody deletes the files: the reader says so, and they come again.
    let files = |folder: &std::path::Path| fs::read_dir(folder).unwrap().flatten().count();
    let folder = stream.folder().to_path_buf();
    assert!((2..=5).contains(&files(&folder)), "{}", files(&folder));
    stream.wait_at_rest();
    for file in fs::read_dir(&folder).unwrap().flatten() {
        fs::remove_file(file.path()).unwrap();
    }
    assert!(read_all(&source) == rig.bytes, "every byte again");
}

/// Regression: parts seen five seconds ago buffered again, and the read-ahead was far too short for
/// the line. The whole clip comes behind the first read, and a part that was fetched is read from the
/// disk, also when the clip was closed meanwhile.
#[test]
fn the_whole_clip_is_fetched_behind_the_first_read_and_what_is_held_is_never_fetched_again() {
    let rig = Rig::new("whole", 120);
    let mut env = env_with_lanes(5);
    env.setup.whole = true;
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env);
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
    // Nothing flies any more: the timeline shows every block (`blocks`, In order).
    stream.wait_at_rest();
    assert_eq!(stream.map().spans(), [(0.0, 1.0)]);
    // Seeks into what is held: the start, the middle, the end.
    for at in [0, far, blocks - 1, 1, far - 1] {
        let read = source.read_at(at * BLOCK, &mut buffer).unwrap();
        assert_eq!(&buffer[..read], rig.slice((at * BLOCK, u64::try_from(read).unwrap())));
    }
    assert_eq!(rig.slow.reads(), requests, "what is held is read from the disk");
    drop((source, stream));

    // The user opens the clip again: it plays without a request, and so does a download of it.
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env_with_lanes(5));
    assert_eq!(stream.stats().held, blocks);
    assert_eq!(read_all(&source), rig.bytes);
    let clip = ClipId::from_u128(1);
    let parts = HeldParts::cut_by(&rig.cache, clip, &rig.copy, &env_with_lanes(5).setup);
    let mut into = Collected { bytes: Vec::new(), room: vec![0; 70_000] };
    let mut came = 0;
    while came < source.len() {
        let range = ByteRange { start: came, len: source.len() - came };
        came += parts.as_ref().unwrap().give(range, &mut into).unwrap();
    }
    assert_eq!(into.bytes, rig.bytes);
    assert_eq!(rig.slow.reads(), requests);
}

/// Bytes a test takes as a transfer does.
struct Collected {
    bytes: Vec<u8>,
    room: Vec<u8>,
}

impl Sink for Collected {
    fn room(&mut self) -> &mut [u8] {
        &mut self.room
    }
    fn came(&mut self, count: usize) -> std::io::Result<()> {
        self.bytes.extend_from_slice(&self.room[..count]);
        Ok(())
    }
}

#[test]
fn a_replaced_object_ends_the_stream_for_good_and_takes_its_cache() {
    let rig = Rig::new("replaced", 60);
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env(None));
    let mut buf = [0_u8; 64];
    assert_eq!(source.read_at(0, &mut buf).unwrap(), 64);
    stream.wait_for(|seen| seen.stats.held == 5);

    // Another video under the same name: the copy's ETag no longer matches.
    let mut other = rig.bytes.clone();
    other.reverse();
    rig.slow.inner.put_object(&rig.copy.object, &other);
    let far = source.len() - 64;
    assert!(source.read_at(far, &mut buf).is_err(), "no byte of the other object");
    assert_eq!(stream.ended(), Some(Ended::Replaced));
    assert!(source.read_at(0, &mut buf).is_err(), "nor a block fetched before: no mixed picture");
    assert_eq!(rig.cache.size().as_bytes(), 0, "the blocks of the object that was are gone");
    drop(source);

    // A new view of the same copy fails the same way and holds nothing.
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env(None));
    assert!(source.read_at(0, &mut buf).is_err());
    assert_eq!(stream.ended(), Some(Ended::Replaced));
    assert_eq!(rig.cache.size().as_bytes(), 0);
}

#[test]
fn a_lost_connection_is_tried_for_a_while_then_said_and_another_stream_goes_on() {
    let rig = Rig::new("lost", 60);
    let clock = StepClock::new();
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env_on(&clock));
    let mut buf = [0_u8; 64];
    source.read_at(0, &mut buf).unwrap();
    let before = stream.wait_for(|seen| seen.stats.held == 5 && seen.at_rest()).stats.requests;

    rig.slow.fail_reads(Some(Problem::Unreachable));
    let far = source.len() - 64;
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| source.read_at(far, &mut [0_u8; 64]));
        // The pause before each new try: it doubles from the first up to half the patience. The
        // sixth try is the first after the patience of 400 ms, and its failure the stream's end.
        for (tries, pause) in (1..).zip([20, 40, 80, 160, 200]) {
            let tried = before + tries;
            let seen = stream.wait_for(|seen| seen.stats.requests == tried && seen.at_rest());
            assert_eq!(seen.ended, None, "try {tries}");
            assert_eq!(source.handle().state(), HeldState::Buffering);
            clock.advance(TimeSpan::from_millis(pause));
        }
        let failed = reader.join().unwrap();
        assert!(failed.is_err(), "the read ends once the patience is used up");
    });
    assert_eq!(stream.stats().requests, before + 6);
    assert_eq!(stream.ended(), Some(Ended::Lost));
    assert!(stream.detail().is_some());
    assert_eq!(source.handle().why_lost(), Some(Ended::Lost.sentence().source().to_owned()));
    assert!(source.read_at(far, &mut buf).is_err(), "and fails at once while lost");
    assert_eq!(source.read_at(0, &mut buf).unwrap(), 64, "a block on the disk still reads");
    drop((source, stream));

    // The line is back and the user tries again: the same read succeeds, on another stream.
    rig.slow.fail_reads(None);
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env_on(&clock));
    assert_eq!(stream.stats().held, 5, "it starts with what is here");
    assert_eq!(source.read_at(far, &mut buf).unwrap(), 64);
    assert_eq!(buf, rig.bytes[rig.bytes.len() - 64..]);

    // A failure that passes within the patience is never shown: the read just takes longer.
    let middle = source.len() / 2;
    let before = stream.wait_at_rest().stats.requests;
    rig.slow.fail_reads(Some(Problem::Busy));
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| source.read_at(middle, &mut [0_u8; 64]));
        let seen = stream.wait_for(|seen| seen.stats.requests == before + 1 && seen.at_rest());
        assert_eq!((seen.ended, seen.is_awaited), (None, true));
        rig.slow.fail_reads(None);
        clock.advance(TimeSpan::from_millis(20));
        assert_eq!(reader.join().unwrap().unwrap(), 64);
    });
    assert_eq!(stream.ended(), None);
}

#[test]
fn a_target_that_refuses_or_lost_the_object_ends_the_stream_with_its_reason() {
    for (problem, why) in [
        (Problem::KeysRefused, Ended::Refused),
        (Problem::NoBucket, Ended::Refused),
        (Problem::Missing, Ended::Gone),
        (Problem::Unsupported, Ended::Unusable),
    ] {
        let rig = Rig::new("ended", 20);
        rig.slow.fail_reads(Some(problem));
        let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env(None));
        assert!(source.read_at(0, &mut [0_u8; 8]).is_err());
        assert_eq!(stream.ended(), Some(why));
    }
    // A copy that is not verified, or a target that cannot serve ranges, opens no stream.
    let rig = Rig::new("unplayable", 20);
    let open_with = |copy: &crate::CloudCopy| {
        let clip = StreamedClip { clip: ClipId::from_u128(1), copy, bitrate: FAST };
        Stream::open(Arc::clone(&rig.target), &rig.cache, &clip, env(None))
            .map(|_| ())
            .map_err(|error| error.kind())
    };
    let unverified = crate::CloudCopy { verified: false, ..rig.copy.clone() };
    assert_eq!(open_with(&unverified), Err(std::io::ErrorKind::InvalidInput));
    let traits = TargetTraits { reads_ranges: false, ..rig.target.traits() };
    rig.slow.inner.set_traits(traits);
    assert_eq!(open_with(&rig.copy), Err(std::io::ErrorKind::InvalidInput));
}

#[test]
fn the_fetch_thread_is_placed_at_its_start_and_before_every_run() {
    let rig = Rig::new("placement", 20);
    let calls = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&calls);
    let placement: super::Placement = Arc::new(move || {
        assert_eq!(std::thread::current().name(), Some("cloud-fetch"));
        counted.fetch_add(1, Ordering::SeqCst);
    });
    let (source, stream) =
        open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env(Some(placement)));
    read_all(&source);
    assert_eq!(calls.load(Ordering::SeqCst), stream.stats().blocks + 1);
}

#[test]
fn a_recording_opens_from_its_layout_object_without_a_request_for_the_video() {
    let rig = Rig::new("layout", 0);
    let local = rig.local();
    assert!(local.is_fragmented());
    assert_eq!(fetch_layout(rig.target.as_ref(), &rig.copy).unwrap(), None, "none stored yet");

    // The uploader's half: the walk of the local file, bound to the copy, beside the video.
    let whole = bsp_media::FileSource::open(&rig.dir.join("clip.mp4")).unwrap();
    let stored = layout_to_store(&whole, &rig.copy).unwrap();
    let name = layout_object(&rig.copy).unwrap();
    assert_eq!(name, format!("{ROOT}/cs2/clip.bsplayout"));
    rig.slow.inner.put_object(&name, &stored);
    let layout = fetch_layout(rig.target.as_ref(), &rig.copy).unwrap().expect("the stored layout");

    let mut setup = env(None);
    setup.setup.block = 16 << 10;
    setup.setup.ahead = 0;
    let before = rig.slow.reads();
    let (source, _stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &setup);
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
    let stale = layout_to_store(&whole, &earlier).unwrap();
    rig.slow.inner.put_object(&name, &stale);
    assert_eq!(fetch_layout(rig.target.as_ref(), &rig.copy).unwrap(), None);
    rig.slow.inner.put_object(&name, b"not a layout");
    assert_eq!(fetch_layout(rig.target.as_ref(), &rig.copy).unwrap(), None);
}

/// A lane that fetched the clip's start at the open raced the first read (on a
/// busy machine a preview's stream held three blocks more than its pieces, and the test below
/// waited for a count that had passed). A stream sends nothing before its first read.
#[test]
fn a_stream_sends_no_request_before_its_first_read() {
    let rig = Rig::new("idle", 20);
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env_with_lanes(5));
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
    let rig = Rig::new("near", 120);
    let mut near = env_with_lanes(5);
    near.setup = super::StreamSetup {
        ahead: 2 * BLOCK,
        ahead_span: TimeSpan::ZERO,
        ahead_most: u64::MAX,
        ..near.setup
    };
    let (preview, previewed) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &near);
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
    let (full, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &whole);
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
    let mut seen = Vec::new();
    for run in [BLOCK, 16 * BLOCK] {
        let rig = Rig::new("runs", 120);
        let mut env = env_with_lanes(5);
        env.setup.whole = true;
        env.setup.run = run;
        let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env);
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

/// Regression: 40 refused requests in 13 s. A stream the storage refused asks nothing more by
/// itself: only the user's "Try again" does, with another stream.
#[test]
fn a_refused_stream_asks_nothing_more() {
    let rig = Rig::new("refused", 120);
    let clock = StepClock::new();
    let mut env = env_on(&clock);
    (env.setup.whole, env.setup.lanes) = (true, 5);
    rig.slow.fail_reads(Some(Problem::KeysRefused));
    let (source, stream) = open(&rig.target, &rig.cache, (1, &rig.copy), FAST, &env);
    assert!(source.read_at(0, &mut [0_u8; 8]).is_err());
    assert_eq!(stream.ended(), Some(Ended::Refused));
    let first = stream.wait_at_rest().stats.requests;
    assert!(first <= 5, "the lanes that asked with the first read: {first}");
    for _ in 0..3 {
        assert!(source.read_at(BLOCK, &mut [0_u8; 8]).is_err());
        clock.advance(TimeSpan::from_secs(60));
        assert_eq!(stream.wait_at_rest().stats.requests, first);
    }
}
