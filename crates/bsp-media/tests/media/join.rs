//! Joins: whole pictures, one timeline, the sound in step and nothing re-encoded.

use bsp_media::codec::av1::strip_temporal_delimiters;
use bsp_media::test_support::{TempDir, fixture, frames, write_clip, write_nal_clip};
use bsp_media::{MediaError, Mp4File, Part, Placed, join};
use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::time::TimeSpan;

#[test]
fn parts_follow_each_other_from_their_keyframes() {
    let dir = TempDir::new("join");
    let (a, b, dst) = (dir.join("a.mp4"), dir.join("b.mp4"), dir.join("joined.mp4"));
    let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone];
    write_clip(&a, &kinds, None);
    write_clip(&b, &kinds, None);
    // Keyframes stand at 0, 30 and 60: the first part starts at 30, the second at 0.
    let parts = [
        Part { file: &a, start: frames(40), end: frames(70) },
        Part { file: &b, start: frames(5), end: frames(19) },
        Part { file: &a, start: frames(60), end: frames(500) },
    ];
    let mut heard = Vec::new();
    let report = join(&parts, &dst, &mut |done, total| heard.push((done, total))).unwrap();
    let placed = |from, to, at| Placed { from: frames(from), to: frames(to), at: frames(at) };
    assert_eq!(report.parts, [placed(30, 71, 0), placed(0, 20, 41), placed(60, 90, 61)]);
    assert_eq!(report.summary.duration, frames(91));
    assert_eq!(report.audio_tracks, 2);
    let (done, total) = *heard.last().unwrap();
    assert_eq!(done, total, "the last word is the whole");
    assert!(heard.is_sorted());

    let file = Mp4File::open(&dst).unwrap();
    let video = file.track(0).unwrap();
    assert_eq!(video.samples.len(), 91);
    let mut buf = Vec::new();
    for (written, source) in [(0, 30), (40, 70), (41, 0), (60, 19), (61, 60), (90, 89)] {
        file.read_sample(0, written, &mut buf).unwrap();
        assert_eq!(buf, strip_temporal_delimiters(&fixture().frames[source]), "{written}");
        let at = video.presentation_time(video.samples[written].pts);
        assert_eq!(at, frames(i64::try_from(written).unwrap()));
    }
    for part in [0, 41, 61] {
        assert!(video.samples[part].keyframe, "a part starts on a whole picture");
    }
}

#[test]
fn the_sound_of_every_part_is_in_step_with_its_picture() {
    let dir = TempDir::new("join-sound");
    let (src, dst) = (dir.join("a.mp4"), dir.join("joined.mp4"));
    write_clip(&src, &[AudioTrackKind::Game], None);
    let parts: Vec<Part<'_>> = [30, 0, 60, 30]
        .map(|start| Part { file: &src, start: frames(start), end: frames(start + 16) })
        .to_vec();
    let report = join(&parts, &dst, &mut |_, _| {}).unwrap();
    let (joined, source) = (Mp4File::open(&dst).unwrap(), Mp4File::open(&src).unwrap());
    let (track, from) = (joined.track(1).unwrap(), source.track(1).unwrap());
    assert_eq!(track.presentation_time(track.presented_range().0), TimeSpan::ZERO);
    let (mut buf, mut wanted) = (Vec::new(), Vec::new());
    for pair in track.samples.windows(2) {
        assert_eq!(pair[1].pts - pair[0].pts, 1024, "no gap and no overlap");
    }
    let half_frame = TimeSpan::from_hns(1024 * 10_000_000 / 48_000 / 2 + 2);
    for (index, sample) in track.samples.iter().enumerate().skip(1) {
        let at = track.presentation_time(sample.pts);
        // The part whose picture shows at the frame's middle.
        let part = report.parts.iter().rfind(|part| part.at <= at + half_frame).unwrap();
        joined.read_sample(1, index, &mut buf).unwrap();
        let in_step = (0..from.samples.len()).any(|candidate| {
            source.read_sample(1, candidate, &mut wanted).unwrap();
            let shown = from.presentation_time(from.samples[candidate].pts);
            let off = (shown - part.from).as_hns() - (at - part.at).as_hns();
            off.abs() <= half_frame.as_hns() && wanted == buf
        });
        assert!(in_step, "frame {index} at {at:?}");
    }
}

#[test]
fn clips_that_differ_do_not_join() {
    let dir = TempDir::new("join-mixed");
    let (a, b, dst) = (dir.join("a.mp4"), dir.join("b.mp4"), dir.join("joined.mp4"));
    write_clip(&a, &[AudioTrackKind::Game, AudioTrackKind::System], None);
    write_nal_clip(&b, VideoCodec::Hevc);
    let part = |file| Part { file, start: TimeSpan::ZERO, end: frames(10) };
    let error = join(&[part(&a), part(&b)], &dst, &mut |_, _| {}).unwrap_err();
    assert!(matches!(error, MediaError::Unsupported(_)), "{error}");
    assert!(join(&[], &dst, &mut |_, _| {}).is_err());
    assert!(!dst.exists());
    // Sound tracks that differ from the second on: the first stays.
    write_clip(&b, &[AudioTrackKind::Game, AudioTrackKind::Microphone], None);
    let report = join(&[part(&a), part(&b)], &dst, &mut |_, _| {}).unwrap();
    assert_eq!(report.audio_tracks, 1);
}
