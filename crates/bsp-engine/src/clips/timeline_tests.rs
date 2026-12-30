use bsp_media::codec::FrameSample;
use bsp_media::{AudioSpec, TrackSpec, VideoSpec};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::{ByteSize, FrameRate};
use bsp_ring::{FrameKind, ReplayRing};

use super::*;

/// A hand-built 2560x1440 main-profile AV1 sequence header OBU (the layout of bsp-media's codec
/// tests).
pub(crate) const SEQUENCE_HEADER: [u8; 17] = [
    0x0a, 0x0f, 0x00, 0x00, 0x00, 0x42, 0xea, 0x7f, 0xec, 0xf8, 0x04, 0xf3, 0x20, 0x20, 0x20, 0x20,
    0x80,
];

pub(crate) fn video_spec(fps: u32) -> TrackSpec {
    TrackSpec::Video(
        VideoSpec::from_encoder(
            bsp_model::clip::VideoCodec::Av1,
            &SEQUENCE_HEADER,
            FrameRate::fps(fps),
        )
        .unwrap(),
    )
}

pub(crate) fn audio_spec(kind: AudioTrackKind) -> TrackSpec {
    TrackSpec::Audio(AudioSpec::new(kind, &[0x11, 0x90], 0).unwrap())
}

/// The centre of 60 fps slot `n` after `origin`, rounded to 100 ns as the pacer stamps it.
fn slot(origin: Timestamp, n: i64) -> Timestamp {
    origin + TimeSpan::from_hns((n * 10_000_000 + 30) / 60)
}

/// The QPC time of AAC packet `k` of a track whose first sample is at `first`.
fn aac(first: Timestamp, k: i64) -> Timestamp {
    first + TimeSpan::from_hns((k * 1024 * 10_000_000 + 24_000) / 48_000)
}

#[test]
fn video_and_audio_ticks_come_from_qpc_through_ticks_between_anchored_on_the_first_packet() {
    let video = video_spec(60);
    let audio = audio_spec(AudioTrackKind::Game);
    let origin = Timestamp::from_hns(123_456_789);
    let mut video_line = TrackTimeline::new(origin);
    let video_pts: Vec<i64> =
        (0..1_000).map(|n| video_line.pts(&video, slot(origin, n)).unwrap()).collect();
    assert!(video_pts.iter().zip(0..).all(|(pts, n)| *pts == n * 1_500), "60 fps at 90 kHz");

    // The first audio packet starts 7 ms after the keyframe: 336 ticks at 48 kHz.
    let first = origin + TimeSpan::from_millis(7);
    let mut audio_line = TrackTimeline::new(origin);
    let audio_pts: Vec<i64> =
        (0..10_000).map(|k| audio_line.pts(&audio, aac(first, k)).unwrap()).collect();
    assert_eq!(audio_pts[0], 336);
    assert!(audio_pts.windows(2).all(|w| w[1] - w[0] == 1_024), "contiguous AAC stays at 1024");

    // A packet that does not rise is dropped.
    assert_eq!(audio_line.pts(&audio, aac(first, 9_999)), None);
}

#[test]
fn a_snapshot_becomes_samples_per_track_on_the_timeline_of_its_first_keyframe() {
    let mut ring = ReplayRing::new(ByteSize::from_mib(4), TimeSpan::from_secs(60));
    let origin = Timestamp::from_hns(50_000_000);
    for n in 0..180 {
        let kind = if n % 60 == 0 { FrameKind::Key } else { FrameKind::Delta };
        ring.push_video(slot(origin, n), kind, &[1; 500]);
    }
    let first = origin + TimeSpan::from_millis(3);
    for k in 0..140 {
        ring.push_audio(AudioTrackKind::Game, aac(first, k), &[2; 100]);
        ring.push_audio(AudioTrackKind::Microphone, aac(first, k), &[3; 100]);
    }
    let specs = SessionSpecs::default();
    specs.add_audio(audio_spec(AudioTrackKind::Game));
    assert!(specs.tracks().is_none(), "no file before the video spec");
    specs.set_video(video_spec(60));
    let tracks = specs.tracks().unwrap();
    // A window from frame 70: the clip starts at the keyframe of frame 60.
    let snapshot = ring.snapshot(slot(origin, 70), slot(origin, 179), slot(origin, 179)).unwrap();
    let samples = clip_samples(&snapshot, &tracks);
    assert_eq!(samples.metas.len(), 2, "video and the one audio track with a spec");
    let video = &samples.metas[0];
    assert_eq!(video.len(), 120);
    assert!(video[0].keyframe && video[0].pts == 0 && video[0].duration == 1_500);
    assert_eq!(video[119].pts, 119 * 1_500);
    let audio = &samples.metas[1];
    // Audio from the keyframe on: packet 46 is the first at or after frame 60 (1 s).
    let first_audio = (0..1_000).find(|k| aac(first, *k) >= slot(origin, 60)).unwrap();
    assert_eq!(
        audio[0].pts,
        tracks.audio[0].ticks_between(slot(origin, 60), aac(first, first_audio)).unwrap()
    );
    assert!(audio.windows(2).all(|w| w[1].pts - w[0].pts == 1_024));
    assert!(audio.iter().all(|s| s.duration == 1_024 && s.size == 100));
    // Each sample's bytes are its packet's: the game track's, not the microphone's.
    let mut reader = snapshot.reader();
    for packet in &samples.packets[1] {
        assert_eq!(reader.data(packet).unwrap(), [2; 100]);
    }
    assert_eq!(samples.packets.iter().map(Vec::len).sum::<usize>(), 120 + audio.len());
}

#[test]
fn audio_specs_keep_the_track_order_whatever_order_they_arrive_in() {
    let specs = SessionSpecs::default();
    specs.set_video(video_spec(144));
    specs.add_audio(audio_spec(AudioTrackKind::Microphone));
    specs.add_audio(audio_spec(AudioTrackKind::Game));
    let tracks = specs.tracks().unwrap();
    assert_eq!(tracks.audio_index(AudioTrackKind::Game), Some(1));
    assert_eq!(tracks.audio_index(AudioTrackKind::Microphone), Some(2));
    assert_eq!(tracks.audio_index(AudioTrackKind::System), None);
    assert_eq!(tracks.all().len(), 3);
}

/// Every resume of a parked replay buffer publishes its audio specs again (module doc, One audio
/// spec per kind): two of one kind leave one, and another one of a kind replaces the kept one.
#[test]
fn two_audio_specs_of_one_kind_leave_one() {
    let specs = SessionSpecs::default();
    specs.set_video(video_spec(60));
    let game = audio_spec(AudioTrackKind::Game);
    assert_eq!(specs.add_audio(game.clone()), AudioPublished::First);
    assert_eq!(specs.add_audio(audio_spec(AudioTrackKind::Microphone)), AudioPublished::First);
    for _resume in 0..5 {
        assert_eq!(specs.add_audio(game.clone()), AudioPublished::Same);
    }
    let tracks = specs.tracks().unwrap();
    assert_eq!(tracks.audio.len(), 2, "one spec per kind");
    assert_eq!(tracks.audio_index(AudioTrackKind::Game), Some(1));

    let other = TrackSpec::Audio(AudioSpec::new(AudioTrackKind::Game, &[0x12, 0x10], 0).unwrap());
    assert_eq!(specs.add_audio(other.clone()), AudioPublished::Differs);
    let tracks = specs.tracks().unwrap();
    assert_eq!(tracks.audio, [other, audio_spec(AudioTrackKind::Microphone)], "replaced in place");
}

/// A differing audio spec begins a generation (module doc, One audio spec per kind): the ring is
/// cleared before the spec is replaced, so a clip at any step pairs each spec with its own
/// packets. Replaced first, a clip before the clear took the new spec over the old packets.
#[test]
fn a_clip_while_an_audio_spec_changes_pairs_each_spec_with_its_own_packets() {
    use crate::ring::SharedRing;
    use bsp_ring::PacketKind;

    let ring = SharedRing::new(ByteSize::from_mib(4), TimeSpan::from_secs(60));
    let origin = Timestamp::from_hns(50_000_000);
    let specs = SessionSpecs::default();
    specs.set_video(video_spec(60));
    let old = audio_spec(AudioTrackKind::Game);
    assert_eq!(
        specs.publish_audio(old.clone(), |_, _| panic!("no generation")),
        AudioPublished::First
    );
    for n in 0..60 {
        ring.push_video(slot(origin, n), n == 0, FrameSample::Whole(&[1; 500]));
    }
    for k in 0..40 {
        ring.push_audio(AudioTrackKind::Game, aac(origin, k), &[2; 100]);
    }
    let end = slot(origin, 59);
    let game_packets = |snapshot: &bsp_ring::Snapshot| {
        snapshot.iter().filter(|p| p.kind == PacketKind::Audio(AudioTrackKind::Game)).count()
    };
    assert_eq!(
        specs.publish_audio(old.clone(), |_, _| panic!("no generation")),
        AudioPublished::Same
    );

    let new = TrackSpec::Audio(AudioSpec::new(AudioTrackKind::Game, &[0x12, 0x10], 0).unwrap());
    let mut cleared = false;
    let published = specs.publish_audio(new.clone(), |specs, video| {
        // A clip before the clear: the old spec over the old packets.
        let (tracks, snapshot) = ring.clip(specs, origin, end, end).unwrap();
        assert_eq!((tracks.audio, game_packets(&snapshot)), (vec![old.clone()], 40));
        drop(snapshot);
        ring.start_over(specs, video);
        // A clip after the clear, before the spec is replaced: no packet of the old spec is left.
        assert!(ring.clip(specs, origin, end, end).is_err(), "the ring holds nothing");
        cleared = true;
    });
    assert_eq!(published, AudioPublished::Differs);
    assert!(cleared, "the generation began");
    // The new spec over the new packets only.
    for n in 60..120 {
        ring.push_video(slot(origin, n), n == 60, FrameSample::Whole(&[1; 500]));
    }
    ring.push_audio(AudioTrackKind::Game, aac(origin, 50), &[3; 100]);
    let end = slot(origin, 119);
    let (tracks, snapshot) = ring.clip(&specs, origin, end, end).unwrap();
    assert_eq!((tracks.audio, game_packets(&snapshot)), (vec![new], 1));
}
