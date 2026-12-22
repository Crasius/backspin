//! The stream against the local S3 server on loopback (rule `testing`, End to end): `cargo test -p
//! bsp-cloud -- --ignored net_stream`. Where the server comes from is in `tests/server/mod.rs`. The
//! times it prints are its numbers: the first frame and a seek with 20 ms and 100 ms added to every
//! request.
//!
//! "First frame" and "seek" end when the reader holds the frame's bytes; the decode of a frame
//! follows on the player's thread and is not the line's part.

#[expect(dead_code, reason = "the harness of tests/s3_local.rs, of which this file uses a part")]
#[path = "../../tests/server/mod.rs"]
mod server;

use std::fs;
use std::sync::Arc;
use std::time::Duration;

use crate::{CloudCopy, TargetId};
use bsp_media::Mp4File;
use bsp_media::test_support::fixture;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, QpcClock};
use bsp_model::units::{Bitrate, ByteSize};
use bsp_testkit::Watchdog;

use super::test_target::{Slow, TestDir, video_ranges, write_long_clip};
use super::{Cache, RemoteSource, StreamEnv, StreamSetup, StreamState, StreamedClip};
use crate::pace::{Pace, Progress};
use crate::target::s3::S3Target;
use crate::target::{RemoteRef, Target};
use crate::transfer::{FileUpload, Transfer};
use crate::verify::Verdict;
use crate::wait::StopSignal;

const DEADLINE: Duration = Duration::from_secs(300);

/// The 2-minute clip in the test bucket under a folder of this test, and its verified copy.
struct Stored {
    /// Keeps a server this run started alive.
    server: Arc<server::Server>,
    prefix: String,
    dir: TestDir,
    target: S3Target,
    copy: CloudCopy,
    bytes: Vec<u8>,
}

impl Stored {
    fn new(name: &str) -> Self {
        let dir = TestDir::new(name);
        let path = dir.join("clip.mp4");
        write_long_clip(&path, 120);
        let prefix = format!("e2e/stream-{name}-{}", std::process::id());
        let server = server::server();
        let target = server.target(&prefix, false);
        let (clock, stop, progress) = (QpcClock, StopSignal::new(), Progress::new());
        let pace = Pace::free(&clock, &stop);
        let id = TargetId::new("local").unwrap();
        let uploaded = Transfer::new(&target, &pace, &progress)
            .upload_file(&FileUpload {
                clip: ClipId::from_u128(7),
                target: &id,
                path: &path,
                name: "cs2/clip.mp4",
                journal: &dir.join("journal.json"),
                checksum: false,
            })
            .unwrap();
        assert_eq!(uploaded.verdict, Verdict::Verified);
        let copy = CloudCopy {
            beside: std::collections::BTreeMap::new(),
            target: id,
            object: uploaded.remote.object.clone(),
            size: uploaded.file.size,
            file_modified: uploaded.file.modified,
            etag: uploaded.remote.etag.unwrap(),
            crc64nvme: None,
            uploaded: clock.wall_now(),
            verified: true,
        };
        let bytes = fs::read(&path).unwrap();
        Self { server, prefix, dir, target, copy, bytes }
    }

    fn slice(&self, (offset, len): (u64, u64)) -> &[u8] {
        let start = usize::try_from(offset).unwrap();
        &self.bytes[start..start + usize::try_from(len).unwrap()]
    }
}

impl Drop for Stored {
    fn drop(&mut self) {
        if let Err(error) = self.target.delete(&RemoteRef::named(self.copy.object.clone())) {
            println!("the test object stays in the test bucket: {error}");
        }
    }
}

fn env() -> StreamEnv {
    StreamEnv {
        clock: Arc::new(QpcClock),
        placement: Arc::new(|| {}),
        game: Arc::new(|| false),
        setup: StreamSetup::default(),
    }
}

#[test]
#[ignore = "net: local s3 server"]
fn net_stream_first_frame_and_seek_at_20_and_100_ms_and_the_whole_clip_held() {
    let _watchdog = Watchdog::new("net-stream", DEADLINE);
    let stored = Stored::new("times");
    let local = Mp4File::open(&stored.dir.join("clip.mp4")).unwrap();
    let video = local.video_track().unwrap();
    let ticks = 2700 * fixture().frame_ticks();
    let keyframe = local.keyframe_at_or_before(video, ticks).unwrap();
    let (first, sought) =
        (video_ranges(&local, 0..1)[0], video_ranges(&local, keyframe..keyframe + 1)[0]);
    // The clip's bitrate from its size and length, as the app computes it.
    let seconds = u64::try_from(local.duration().as_millis()).unwrap() / 1000;
    let bitrate =
        Bitrate::from_bps(u32::try_from(stored.copy.size.as_bytes() * 8 / seconds).unwrap());
    let path = stored.dir.join("only-in-the-cloud.mp4");
    let clip =
        StreamedClip { clip: ClipId::from_u128(7), copy: &stored.copy, path: &path, bitrate };

    for added in [0_u64, 20, 100] {
        let line = stored.server.target(&stored.prefix, false);
        let slow = Arc::new(Slow::with_latency(line, Duration::from_millis(added)));
        let target: Arc<dyn Target> = Arc::clone(&slow) as Arc<dyn Target>;
        let cache = Cache::open(
            stored.dir.join(&format!("cache-{added}")),
            ByteSize::from_gib(1),
            Arc::new(QpcClock),
        );
        let started = QpcClock.now();
        let (source, stream) =
            RemoteSource::open(Arc::clone(&target), &cache, &clip, env()).unwrap();
        let file = Mp4File::from_source(Box::new(source)).unwrap();
        let mut sample = Vec::new();
        file.read_sample(video, 0, &mut sample).unwrap();
        let first_frame = QpcClock.now().since(started);
        assert_eq!(sample, stored.slice(first));
        let requests = slow.reads();

        let started = QpcClock.now();
        file.read_sample(video, keyframe, &mut sample).unwrap();
        let seek = QpcClock.now().since(started);
        assert_eq!(sample, stored.slice(sought));
        println!(
            "+{added} ms per request: first frame {} ms after {requests} request(s), seek {} ms; \
             {} of {} blocks",
            first_frame.as_millis(),
            seek.as_millis(),
            stream.stats().held,
            stream.stats().blocks,
        );
        assert_eq!(stream.state(), StreamState::Ready);

        // The whole clip comes behind the reader; then every read is the disk's.
        let filling = QpcClock.now();
        stream.wait_for(|seen| seen.stats.held == seen.stats.blocks);
        println!(
            "+{added} ms per request: {} blocks all held {} ms after the seek",
            stream.stats().blocks,
            QpcClock.now().since(filling).as_millis(),
        );
        let before = slow.reads();
        let asked = QpcClock.now();
        file.read_sample(video, keyframe, &mut sample).unwrap();
        let micros = QpcClock.now().since(asked).as_hns() / 10;
        println!("+{added} ms per request: a seek into a held part {micros} us");
        read_through(file.source(), &stored.bytes);
        assert_eq!(slow.reads(), before, "what is held is read from the disk, not the line");
    }
}

/// The read-ahead's rate beside a game is the unit test's (`remote_tests`, on a manual clock);
/// here the replaced object against a real server.
#[test]
#[ignore = "net: local s3 server"]
fn net_stream_a_replaced_object_fails_every_read_and_takes_its_cache() {
    let _watchdog = Watchdog::new("net-stream-replaced", DEADLINE);
    let stored = Stored::new("replaced");
    let target: Arc<dyn Target> = Arc::new(stored.server.target(&stored.prefix, false));
    let cache = Cache::open(stored.dir.join("cache"), ByteSize::from_gib(1), Arc::new(QpcClock));
    // A game runs: one lane reads ahead at 1.5 times 2 Mbit/s, so the clip's end is still
    // missing when the object is replaced.
    let bitrate = Bitrate::from_mbps(2);
    let path = stored.dir.join("only-in-the-cloud.mp4");
    let clip =
        StreamedClip { clip: ClipId::from_u128(7), copy: &stored.copy, path: &path, bitrate };
    let mut setup = env();
    setup.game = Arc::new(|| true);
    let (source, stream) = RemoteSource::open(Arc::clone(&target), &cache, &clip, setup).unwrap();
    let mut buf = [0_u8; 64];
    assert_eq!(bsp_media::ByteSource::read_at(&source, 0, &mut buf).unwrap(), 64);
    let held = stream.wait_for(|seen| seen.stats.read_ahead >= super::BLOCK).stats;
    assert!(held.held < held.blocks, "{held:?}");

    // The same name gets other bytes: the next request says so, and nothing reads any more.
    let other = stored.dir.join("other.mp4");
    fs::write(&other, vec![7_u8; 300_000]).unwrap();
    let (clock, stop, progress) = (QpcClock, StopSignal::new(), Progress::new());
    let pace = Pace::free(&clock, &stop);
    let id = TargetId::new("local").unwrap();
    Transfer::new(target.as_ref(), &pace, &progress)
        .upload_file(&FileUpload {
            clip: ClipId::from_u128(8),
            target: &id,
            path: &other,
            name: "cs2/clip.mp4",
            journal: &stored.dir.join("journal-2.json"),
            checksum: false,
        })
        .unwrap();
    let far = bsp_media::ByteSource::len(&source) - 64;
    assert!(bsp_media::ByteSource::read_at(&source, far, &mut buf).is_err());
    assert_eq!(stream.state(), StreamState::Replaced);
    assert!(bsp_media::ByteSource::read_at(&source, 0, &mut buf).is_err(), "no mixed picture");
    assert_eq!(cache.size().as_bytes(), 0);
}

fn read_through(source: &dyn bsp_media::ByteSource, expected: &[u8]) {
    let mut out = vec![0_u8; expected.len()];
    let mut got = 0;
    while got < out.len() {
        let read = source.read_at(u64::try_from(got).unwrap(), &mut out[got..]).unwrap();
        assert!(read > 0);
        got += read;
    }
    assert!(out == expected, "the object's bytes");
}
