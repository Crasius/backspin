use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, TryLockError, mpsc};

use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::ByteSize;
use bsp_ring::PacketKind;
use bsp_testkit::count_allocations;

use super::*;
use crate::clips::timeline::tests::video_spec;
use crate::recording::feed::{Cut, feed};

thread_local! {
    /// What [`SharedRing::clip`] runs on this thread between its reads of the tracks and the
    /// packets, once.
    static BETWEEN_READS: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

/// The seam [`SharedRing::clip`] calls between its two reads.
pub(super) fn between_reads() {
    if let Some(hook) = BETWEEN_READS.with_borrow_mut(Option::take) {
        hook();
    }
}

/// 60 fps frames in 100 ns.
const FRAME: i64 = 166_667;
/// One AAC packet: 1024 frames at 48 kHz.
const AAC: i64 = 213_333;

fn video_at(frame: i64) -> Timestamp {
    Timestamp::from_hns(10_000_000 + frame * FRAME)
}

#[test]
fn encoder_drain_and_audio_packets_into_the_ring_and_the_feed_allocate_nothing() {
    let ring = Arc::new(SharedRing::new(ByteSize::from_mib(8), TimeSpan::from_secs(30)));
    let mut video = VideoRoute::new(Arc::clone(&ring), Arc::default());
    let mut audio = AudioRoute::new(Arc::clone(&ring), AudioTrackKind::Game);
    let (video_feed, mut video_out) = feed(4 << 20);
    let (audio_feed, mut audio_out) = feed(1 << 20);
    video.attach(video_feed);
    audio.attach(audio_feed);
    let frame = vec![0x5A_u8; 20_000];
    let packet = vec![0x11_u8; 400];
    let mut buf = Vec::with_capacity(32_000);
    let mut step = |n: i64| {
        video.packet(video_at(n), n % 60 == 0, &frame);
        // Audio runs at 48000 / 1024 packets a second, a little below the video rate.
        let at = Timestamp::from_hns(10_000_000 + n * AAC * 3 / 4);
        audio.packet(at, &packet);
        while video_out.next(&mut buf, |_| ()).is_some() {}
        while audio_out.next(&mut buf, |_| ()).is_some() {}
    };
    // Warm-up: 8 MiB at 20 KB a frame fills after about 420 frames; past that the ring evicts
    // and reuses its blocks.
    for n in 0..2_000 {
        step(n);
    }
    let ((), allocations) = count_allocations(|| {
        for n in 2_000..12_000 {
            step(n);
        }
    });
    assert_eq!(allocations, 0);
    assert!(!video_out.overflowed() && !video_out.is_finished(), "the feed kept up");
}

/// A parked run's ring (`bsp_ring`, Stretches): the routes keep pushing without an allocation
/// across parks and resumes, a clip is cut to the stretch that serves its anchor, and the status'
/// span leaves the holes out.
#[test]
fn clips_keep_to_the_stretch_of_their_anchor_and_parks_allocate_nothing() {
    // A 5 s buffer: once warm, every cycle evicts as much as it adds.
    let ring = Arc::new(SharedRing::new(ByteSize::from_mib(32), TimeSpan::from_secs(5)));
    let specs = Arc::new(SessionSpecs::default());
    let mut video = VideoRoute::new(Arc::clone(&ring), Arc::clone(&specs));
    let mut audio = AudioRoute::new(Arc::clone(&ring), AudioTrackKind::Game);
    video.opened(video_spec(60));
    let frame = vec![0x5A_u8; 20_000];
    let packet = vec![0x11_u8; 400];
    // Per cycle of 3 s: 2 s buffered, a park, a hole of 1 s.
    let mut cycle = |c: i64| {
        for n in c * 180..c * 180 + 120 {
            video.packet(video_at(n), n % 60 == 0, &frame);
            audio.packet(video_at(n), &packet);
        }
        ring.lock().park();
    };
    for c in 0..20 {
        cycle(c);
    }
    let ((), allocations) = count_allocations(|| {
        for c in 20..40 {
            cycle(c);
        }
    });
    assert_eq!(allocations, 0, "pushes and parks");

    let (stretch, last) = (video_at(38 * 180), video_at(38 * 180 + 119));
    let window = (video_at(37 * 180), video_at(39 * 180 + 119));
    let anchor = stretch + TimeSpan::from_secs(1);
    let (_, snapshot) = ring.clip(&specs, window.0, window.1, anchor).unwrap();
    assert_eq!((snapshot.start(), snapshot.end()), (stretch, last));
    assert!(snapshot.iter().all(|p| p.pts >= stretch && p.pts <= last), "one stretch only");
    // Anchored in the hole after the newest stretch of a parked ring: nothing serves it.
    let hole = video_at(39 * 180 + 150);
    let gap = ring.clip(&specs, hole, hole + TimeSpan::from_secs(1), hole).map(|_| ());
    assert_eq!(gap, Err(ClipGap::Nothing));
    // The 5 s reach back from the newest packet over the hole into cycle 38, which is held
    // whole; its hole and the one before it do not count.
    let stretches = 2 * video_at(119).since(video_at(0)).as_hns();
    assert_eq!(ring.outer().buffer_span, TimeSpan::from_hns(stretches));
}

#[test]
fn a_video_feed_starts_at_the_first_keyframe_and_an_overflow_drops_it() {
    let ring = Arc::new(SharedRing::new(ByteSize::from_mib(8), TimeSpan::from_secs(30)));
    let mut video = VideoRoute::new(ring, Arc::default());
    let (producer, mut consumer) = feed(4_096);
    video.attach(producer);
    let mut buf = Vec::new();
    video.packet(video_at(0), false, &[1; 100]);
    assert!(consumer.next(&mut buf, |_| ()).is_none(), "a delta frame before the first keyframe");
    video.packet(video_at(1), true, &[2; 100]);
    video.packet(video_at(2), false, &[3; 100]);
    assert_eq!(consumer.next(&mut buf, |r| r.keyframe && r.pts == video_at(1)), Some(true));
    assert_eq!(consumer.next(&mut buf, |r| !r.keyframe && r.pts == video_at(2)), Some(true));
    video.packet(video_at(3), false, &[4; 5_000]);
    assert!(consumer.overflowed() && consumer.is_finished(), "the route dropped the feed");
}

/// The ring's video packets from its first keyframe, as a clip of everything would take them.
fn held(ring: &SharedRing, specs: &SessionSpecs) -> Vec<Timestamp> {
    let Ok((_, snapshot)) =
        ring.clip(specs, Timestamp::default(), video_at(1_000_000), video_at(1_000_000))
    else {
        return Vec::new();
    };
    snapshot.iter().filter(|p| matches!(p.kind, PacketKind::Video(_))).map(|p| p.pts).collect()
}

#[test]
fn another_sequence_header_begins_a_generation_at_its_first_keyframe() {
    let ring = Arc::new(SharedRing::new(ByteSize::from_mib(8), TimeSpan::from_secs(30)));
    let specs = Arc::new(SessionSpecs::default());
    let mut video = VideoRoute::new(Arc::clone(&ring), Arc::clone(&specs));
    let (small, large) = (video_spec(60), video_spec(30));
    video.opened(small.clone());
    assert_eq!(specs.tracks().map(|t| t.video), Some(small.clone()), "the first is published");
    for n in 0..120 {
        video.packet(video_at(n), n % 60 == 0, &[1; 100]);
    }
    video.opened(small.clone());
    video.packet(video_at(120), true, &[1; 100]);
    assert_eq!(held(&ring, &specs).len(), 121, "the same spec keeps the ring");

    video.opened(large.clone());
    assert_eq!(specs.tracks().map(|t| t.video), Some(small), "not before its keyframe");
    video.packet(video_at(121), false, &[1; 100]);
    video.packet(video_at(122), true, &[2; 100]);
    video.packet(video_at(123), false, &[2; 100]);
    assert_eq!(specs.tracks().map(|t| t.video), Some(large));
    assert_eq!(held(&ring, &specs), [video_at(122), video_at(123)], "a clip starts at the change");
}

#[test]
fn a_recording_waits_for_the_expected_generation_or_is_cut_by_one_it_did_not_expect() {
    let ring = Arc::new(SharedRing::new(ByteSize::from_mib(8), TimeSpan::from_secs(30)));
    let specs = Arc::new(SessionSpecs::default());
    let mut video = VideoRoute::new(ring, Arc::clone(&specs));
    video.opened(video_spec(60));
    video.packet(video_at(0), true, &[1; 100]);
    // The encoder took a larger size; a recording starts before its frames arrive.
    video.expect_generation();
    let (producer, mut consumer) = feed(1 << 16);
    video.attach(producer);
    let mut buf = Vec::new();
    video.packet(video_at(1), true, &[1; 100]);
    assert!(consumer.next(&mut buf, |_| ()).is_none(), "an old keyframe does not start it");
    video.opened(video_spec(30));
    video.packet(video_at(2), true, &[2; 100]);
    assert_eq!(consumer.next(&mut buf, |r| r.keyframe && r.pts == video_at(2)), Some(true));

    // A generation the recording did not expect (a rebuilt device that encodes differently).
    video.opened(video_spec(60));
    video.packet(video_at(3), false, &[2; 100]);
    video.packet(video_at(4), true, &[3; 100]);
    assert_eq!(consumer.next(&mut buf, |r| r.pts == video_at(3)), Some(true));
    assert!(consumer.next(&mut buf, |_| ()).is_none() && consumer.is_finished());
    assert_eq!(consumer.cut(), Some(Cut::FormatChanged));
    assert!(!video.is_bound());
}

/// The keyframe NVENC's own GOP put into the frame before a recording's start is still in the
/// encoder when the start comes: it belongs to the time before, like the one before a new format.
#[test]
fn a_keyframe_submitted_before_a_start_or_a_new_format_belongs_to_what_was_before() {
    let ring = Arc::new(SharedRing::new(ByteSize::from_mib(8), TimeSpan::from_secs(30)));
    let specs = Arc::new(SessionSpecs::default());
    let mut video = VideoRoute::new(Arc::clone(&ring), Arc::clone(&specs));
    video.opened(video_spec(60));
    video.submitted();
    let (producer, mut consumer) = feed(1 << 16);
    video.attach(producer);
    video.submitted();
    let mut buf = Vec::new();
    video.packet(video_at(0), true, &[1; 100]);
    assert!(consumer.next(&mut buf, |_| ()).is_none(), "the keyframe of before the start");
    assert!(video.packet(video_at(1), true, &[1; 100]));
    assert_eq!(consumer.next(&mut buf, |r| r.pts), Some(video_at(1)), "the forced one");

    video.submitted();
    assert!(video.reconfigured(video_spec(30)), "the encoder is asked for a keyframe");
    assert!(!video.reconfigured(video_spec(30)), "once");
    video.submitted();
    assert!(video.packet(video_at(2), true, &[1; 100]));
    assert_eq!(specs.tracks().map(|t| t.video), Some(video_spec(60)), "encoded before the change");
    assert_eq!(consumer.next(&mut buf, |r| r.pts), Some(video_at(2)));
    assert!(!video.packet(video_at(3), true, &[2; 100]));
    assert_eq!(specs.tracks().map(|t| t.video), Some(video_spec(30)));
    assert_eq!(held(&ring, &specs), [video_at(3)]);
    assert_eq!(consumer.cut(), Some(Cut::FormatChanged));
}

/// A recording that stops and one that starts while the encoder holds two frames of before: the
/// first gets both, the second begins with its own keyframe, and a cut between them waits for the
/// same two.
#[test]
fn a_recording_ends_with_the_last_frame_submitted_before_its_stop() {
    let ring = Arc::new(SharedRing::new(ByteSize::from_mib(8), TimeSpan::from_secs(30)));
    let mut video = VideoRoute::new(ring, Arc::default());
    let (first, mut first_out) = feed(1 << 16);
    video.attach(first);
    for _ in 0..3 {
        video.submitted();
    }
    video.packet(video_at(0), true, &[1; 100]);
    let (answer, answers) = order::answers();
    video.detach();
    video.cut(answer);
    let (second, mut second_out) = feed(1 << 16);
    video.attach(second);
    for n in 1..5 {
        if n > 2 {
            video.submitted();
        }
        video.packet(video_at(n), n == 3, &[1; 100]);
    }
    assert_eq!(answers.wait(), order::Settled::Whole);
    let read = |feed: &mut crate::recording::feed::FeedConsumer| {
        std::iter::from_fn(|| feed.next(&mut Vec::new(), |r| r.pts)).collect::<Vec<_>>()
    };
    assert_eq!(read(&mut first_out), [video_at(0), video_at(1), video_at(2)]);
    assert!(first_out.is_finished() && first_out.cut().is_none());
    assert_eq!(read(&mut second_out), [video_at(3), video_at(4)]);
}

/// A generation begins on the video thread while a clip reads (`control::clips`, a save):
/// the clip takes the spec and the packets of one generation. Were the tracks read apart from
/// the packets, the generation would begin between the reads, and the clip would pair the old
/// spec (its `av1C`) with the new generation's keyframe.
#[test]
fn a_clip_takes_its_spec_and_its_packets_from_one_generation_while_one_begins() {
    let ring = Arc::new(SharedRing::new(ByteSize::from_mib(8), TimeSpan::from_secs(30)));
    let specs = Arc::new(SessionSpecs::default());
    let mut video = VideoRoute::new(Arc::clone(&ring), Arc::clone(&specs));
    let (old, new) = (video_spec(60), video_spec(30));
    video.opened(old.clone());
    for n in 0..60 {
        video.packet(video_at(n), n == 0, &[1; 100]);
    }
    video.opened(new.clone());
    let (go, wait_for_go) = mpsc::channel();
    let (began, done) = mpsc::channel();
    let encoder = std::thread::spawn(move || {
        wait_for_go.recv().unwrap();
        video.packet(video_at(60), true, &[2; 100]);
        began.send(()).unwrap();
    });
    // Between the clip's reads the generation is let go; the ring's lock must still be held then,
    // so the encoder's push waits for the clip whatever the threads' timing.
    let held = Rc::new(Cell::new(false));
    let (hook_ring, hook_held) = (Arc::clone(&ring), Rc::clone(&held));
    BETWEEN_READS.set(Some(Box::new(move || {
        go.send(()).unwrap();
        let locked = matches!(hook_ring.ring.try_lock(), Err(TryLockError::WouldBlock));
        hook_held.set(locked);
    })));
    let (tracks, snapshot) =
        ring.clip(&specs, Timestamp::default(), video_at(1_000), video_at(1_000)).unwrap();
    done.recv().expect("the generation began after the clip");
    encoder.join().unwrap();

    let mut reader = snapshot.reader();
    let marks: Vec<u8> = snapshot
        .iter()
        .filter(|p| matches!(p.kind, PacketKind::Video(_)))
        .map(|p| reader.data(&p).unwrap()[0])
        .collect();
    let mark = if tracks.video == old { 1 } else { 2 };
    assert!(marks.iter().all(|&m| m == mark), "spec {mark}, packets {marks:?}");
    assert!(held.get(), "the ring's lock is held between the clip's reads");
    assert_eq!((tracks.video, marks.len()), (old, 60));
    let (tracks, snapshot) =
        ring.clip(&specs, Timestamp::default(), video_at(1_000), video_at(1_000)).unwrap();
    assert_eq!((tracks.video, snapshot.packet_count()), (new, 1), "then it began");
}

/// An HEVC or H.264 packet reaches the ring and the feed as its MP4 sample (lengths,
/// no parameter sets), converted in the route's own buffer without an allocation.
#[test]
fn hevc_and_h264_packets_are_routed_as_mp4_samples_without_an_allocation() {
    use bsp_media::test_support::nal_fixture;
    use bsp_model::clip::VideoCodec;

    for codec in [VideoCodec::Hevc, VideoCodec::H264] {
        let fixture = nal_fixture(codec);
        let samples = fixture.samples();
        let ring = Arc::new(SharedRing::new(ByteSize::from_mib(2), TimeSpan::from_secs(30)));
        let mut video = VideoRoute::new(Arc::clone(&ring), Arc::default());
        video.opened(fixture.video.clone());
        let (producer, mut consumer) = feed(1 << 20);
        video.attach(producer);
        let mut buf = Vec::with_capacity(64_000);
        let count = i64::try_from(samples.len()).unwrap();
        let mut step = |n: i64| {
            let index = usize::try_from(n % count).unwrap();
            video.packet(video_at(n), fixture.keyframes[index], &fixture.frames[index]);
            let same = consumer.next(&mut buf, |record| record.data == samples[index]);
            assert_eq!(same, Some(true), "{codec:?} frame {n}: the feed holds the sample");
        };
        for n in 0..2_000 {
            step(n);
        }
        let ((), allocations) = count_allocations(|| {
            for n in 2_000..6_000 {
                step(n);
            }
        });
        assert_eq!(allocations, 0, "{codec:?}");
    }
}
