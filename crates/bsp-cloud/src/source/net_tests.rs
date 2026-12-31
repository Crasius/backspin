//! The stream against the local S3 server on loopback (rule `testing`, End to end): `cargo test -p
//! bsp-cloud -- --ignored net_stream`. Where the server comes from is in `tests/server/mod.rs`. The
//! streams run on a clock that stands still: nothing in them waits a time while the server answers.

#[expect(dead_code, reason = "the harness of tests/s3_local.rs, of which this file uses a part")]
#[path = "../../tests/server/mod.rs"]
mod server;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use crate::{CloudCopy, Objects, TargetId};
use bsp_media::Mp4File;
use bsp_media::test_support::fixture;
use bsp_model::ids::ClipId;
use bsp_model::time::Clock as _;
use bsp_model::units::{Bitrate, ByteSize};

use super::test_target::{Slow, TestDir, video_ranges, write_long_clip};
use super::{Cache, Ended, Near, Stream, StreamEnv, StreamSetup, StreamedClip};
use crate::pace::{Pace, Progress};
use crate::target::s3::S3Target;
use crate::target::{ObjectPlan, Piece, Target};
use crate::transfer::{FileUpload, PART_SIZE, Transfer};
use crate::verify::{Md5, Verdict};
use crate::wait::{StepClock, StopSignal};

/// The 2-minute clip in the test bucket under a folder of this test, and its verified copy.
struct Stored {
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
        let (clock, stop, progress) = (StepClock::new(), StopSignal::new(), Progress::new());
        let pace = Pace::new(&clock, &stop);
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
            sent: std::collections::BTreeMap::new(),
            objects: Objects::default(),
            target: id,
            object: uploaded.remote.object.clone(),
            size: uploaded.file.size,
            file_modified: uploaded.file.modified,
            etag: uploaded.remote.etag.unwrap(),
            crc64nvme: None,
            uploaded: clock.wall_now(),
            verified: true,
            left: Vec::new(),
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
        if let Err(error) = self.target.delete(&self.copy.video()) {
            println!("the test object stays in the test bucket: {error}");
        }
    }
}

fn env() -> StreamEnv {
    let clock = StepClock::new();
    StreamEnv {
        timing: clock.timing(),
        clock: Arc::new(clock),
        placement: Arc::new(|| {}),
        setup: StreamSetup::default(),
    }
}

#[test]
#[ignore = "net: local s3 server"]
fn net_stream_first_frame_and_seek_and_the_whole_clip_held() {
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
    let clip = StreamedClip { clip: ClipId::from_u128(7), copy: &stored.copy, bitrate };

    let slow = Arc::new(Slow::new(stored.server.target(&stored.prefix, false)));
    let target: Arc<dyn Target> = Arc::clone(&slow) as Arc<dyn Target>;
    let cache = Cache::open(stored.dir.join("cache"), ByteSize::from_gib(1));
    let env = env();
    let stream = Stream::open(Arc::clone(&target), &cache, &clip, env).unwrap();
    let source = Near::of(stream.clone(), &clip, Path::new("cloud-only.mp4")).unwrap();
    let file = Mp4File::from_source(Box::new(source)).unwrap();
    let mut sample = Vec::new();
    file.read_sample(video, 0, &mut sample).unwrap();
    assert_eq!(sample, stored.slice(first));
    file.read_sample(video, keyframe, &mut sample).unwrap();
    assert_eq!(sample, stored.slice(sought));
    assert_eq!(stream.ended(), None);

    // The whole clip comes behind the reader; then every read is the disk's.
    stream.wait_for(|seen| seen.stats.held == seen.stats.blocks);
    let before = slow.reads();
    read_through(file.source(), &stored.bytes);
    assert_eq!(slow.reads(), before, "what is held is read from the disk, not the line");
}

/// The replaced object against a real server. The stream keeps a window, so the clip's end is still
/// missing when the object is replaced.
#[test]
#[ignore = "net: local s3 server"]
fn net_stream_a_replaced_object_fails_every_read_and_takes_its_cache() {
    let stored = Stored::new("replaced");
    let target: Arc<dyn Target> = Arc::new(stored.server.target(&stored.prefix, false));
    let cache = Cache::open(stored.dir.join("cache"), ByteSize::from_gib(1));
    let bitrate = Bitrate::from_mbps(2);
    let clip = StreamedClip { clip: ClipId::from_u128(7), copy: &stored.copy, bitrate };
    let env = StreamEnv { setup: StreamSetup::near(), ..env() };
    let stream = Stream::open(Arc::clone(&target), &cache, &clip, env).unwrap();
    let source = Near::of(stream.clone(), &clip, Path::new("cloud-only.mp4")).unwrap();
    let mut buf = [0_u8; 64];
    assert_eq!(bsp_media::ByteSource::read_at(&source, 0, &mut buf).unwrap(), 64);
    let held =
        stream.wait_for(|seen| seen.stats.read_ahead >= super::BLOCK && seen.at_rest()).stats;
    assert!(held.held < held.blocks, "{held:?}");

    // Somebody puts other bytes under the same name: the next request says so, and nothing reads
    // any more.
    let other = vec![7_u8; 300_000];
    let plan = ObjectPlan {
        name: stored.copy.object.clone(),
        is_full_name: true,
        size: ByteSize::from_bytes(300_000),
        part_size: ByteSize::from_bytes(PART_SIZE),
        checksum: false,
        over: None,
    };
    let session = target.begin(&plan, None).unwrap();
    let (md5, mut body) = (Some(Md5::of(&other)), other.as_slice());
    let piece = Piece { number: 1, len: 300_000, md5, crc64nvme: None, body: &mut body, cut: None };
    target.send(&session, piece).unwrap();
    let far = bsp_media::ByteSource::len(&source) - 64;
    assert!(bsp_media::ByteSource::read_at(&source, far, &mut buf).is_err());
    assert_eq!(stream.ended(), Some(Ended::Replaced));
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
