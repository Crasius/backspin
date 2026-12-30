//! Trims: keyframe start, exact edit, audio cut to match, trims of trims and of recordings.

use bsp_media::codec::av1::strip_temporal_delimiters;
use bsp_media::test_support::{AAC_FRAME, TempDir, fixture, frames, record, write_clip};
use bsp_media::{Edit, MediaError, MediaTime, Mp4File, Window, probe, trim};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::TimeSpan;

const FRAME: i64 = 3000;

#[test]
fn a_trim_starts_on_the_keyframe_before_the_in_point_with_an_exact_edit() {
    let dir = TempDir::new("trim-exact");
    let (src, dst) = (dir.join("clip.mp4"), dir.join("trim.mp4"));
    write_clip(&src, &[AudioTrackKind::Game], None);
    // In at frame 40 (keyframe 30), out at frame 70 (inclusive).
    let report = trim(&src, &dst, frames(40), frames(70), &[true]).unwrap();
    assert!(report.exact_start);
    assert_eq!((report.from, report.hidden_lead_in), (frames(40), frames(10)));
    assert_eq!((report.frames, report.video_samples), (31, 41));
    assert_eq!(report.duration, frames(31));

    let file = Mp4File::open(&dst).unwrap();
    let video = file.track(0).unwrap();
    assert_eq!(video.samples.len(), 41);
    assert!(video.samples[0].keyframe);
    let duration = u64::try_from(31 * FRAME).unwrap();
    assert_eq!(video.edit, Edit { empty: 0, media_time: 10 * FRAME, duration });
    assert_eq!(file.duration(), frames(31));
    let fx = fixture();
    let mut buf = Vec::new();
    file.read_sample(0, 10, &mut buf).unwrap();
    assert_eq!(buf, strip_temporal_delimiters(&fx.frames[40]), "the in frame");

    // The audio covers the same span plus one frame of pre-roll, cut to the same length.
    let audio = file.track(1).unwrap();
    assert_eq!(report.audio_samples, [audio.samples.len()]);
    let (start, end) = audio.presented_range();
    assert_eq!(audio.presentation_time(start), TimeSpan::ZERO);
    assert_eq!(audio.spec.span(end - start), frames(31));
    assert!(start >= i64::from(AAC_FRAME), "a pre-roll frame before the in point: {start}");
    // In the source, the in frame (4/3 s) is 64 000 samples into the content, which starts
    // after one frame of priming: packet 63 holds it, packet 62 is the pre-roll.
    file.read_sample(1, 0, &mut buf).unwrap();
    assert_eq!(buf, fx.aac[62]);
}

#[test]
fn a_trim_of_a_trim_stays_frame_exact() {
    let dir = TempDir::new("trim-twice");
    let (src, mid, dst) = (dir.join("clip.mp4"), dir.join("mid.mp4"), dir.join("dst.mp4"));
    write_clip(&src, &[AudioTrackKind::Game], None);
    trim(&src, &mid, frames(40), frames(70), &[true]).unwrap();
    // Frames 5..=10 of the trim are source frames 45..=50; their keyframe is source frame 30. The in
    // point lies inside frame 5, which stays whole.
    let within = frames(5) + TimeSpan::from_millis(20);
    let report = trim(&mid, &dst, within, frames(10), &[true]).unwrap();
    assert_eq!(report.from, frames(5), "what is really gone");
    assert_eq!((report.frames, report.video_samples, report.hidden_lead_in), (6, 21, frames(15)));
    let file = Mp4File::open(&dst).unwrap();
    let mut buf = Vec::new();
    file.read_sample(0, 15, &mut buf).unwrap();
    assert_eq!(buf, strip_temporal_delimiters(&fixture().frames[45]));
    assert_eq!(file.duration(), frames(6));
}

#[test]
fn a_trim_drops_unwanted_audio_and_clamps_points_to_the_clip() {
    let dir = TempDir::new("trim-audio");
    let (src, dst) = (dir.join("clip.mp4"), dir.join("trim.mp4"));
    write_clip(&src, &[AudioTrackKind::Game], None);
    let report =
        trim(&src, &dst, TimeSpan::from_secs(-5), TimeSpan::from_secs(60), &[false]).unwrap();
    assert_eq!((report.frames, report.audio_samples.as_slice()), (90, &[0][..]));
    let file = Mp4File::open(&dst).unwrap();
    assert_eq!(file.tracks().len(), 1);
    assert_eq!(file.duration(), TimeSpan::from_secs(3));
    let flags = trim(&src, &dst, frames(1), frames(2), &[]);
    assert!(matches!(flags, Err(MediaError::InvalidInput(_))), "one flag per audio track");
    let backwards = trim(&src, &dst, frames(9), frames(2), &[true]);
    assert!(matches!(backwards, Err(MediaError::InvalidInput(_))));
}

/// The clip starts in the middle of frame 10: a cut from its start keeps the rest of that frame, and the
/// sound that belongs to it.
#[test]
fn a_cut_from_within_a_frame_starts_with_the_rest_of_it() {
    let dir = TempDir::new("trim-within");
    let (src, dst) = (dir.join("clip.mp4"), dir.join("trim.mp4"));
    let at = |halves: i64| MediaTime::new(halves * FRAME / 2, 90_000);
    let window = Window { start: at(21), end: at(60) };
    write_clip(&src, &[AudioTrackKind::Game], Some(window));
    assert_eq!(probe(&src).unwrap().frames, 20, "the one at its start is one of them");
    let report = trim(&src, &dst, TimeSpan::ZERO, frames(4), &[true]).unwrap();
    assert_eq!((report.frames, report.video_samples, report.from), (5, 15, TimeSpan::ZERO));
    let file = Mp4File::open(&dst).unwrap();
    let duration = u64::try_from(9 * FRAME / 2).unwrap();
    let video = file.track(0).unwrap();
    assert_eq!(video.edit, Edit { empty: 0, media_time: 21 * FRAME / 2, duration });
    let audio = file.track(1).unwrap();
    let (start, end) = audio.presented_range();
    assert_eq!(audio.presentation_time(start), TimeSpan::ZERO);
    assert_eq!(audio.spec.span(end - start), video.presented_duration());
}

#[test]
fn a_fragmented_recording_trims_into_a_fast_start_clip() {
    let dir = TempDir::new("trim-recording");
    let (src, dst) = (dir.join("rec.mp4"), dir.join("trim.mp4"));
    record(&src);
    let report = trim(&src, &dst, frames(61), frames(89), &[true]).unwrap();
    assert_eq!((report.frames, report.video_samples, report.hidden_lead_in), (29, 30, frames(1)));
    let file = Mp4File::open(&dst).unwrap();
    assert!(!file.is_fragmented());
    assert_eq!(file.duration(), frames(29));
    let audio = file.track(1).unwrap();
    assert_eq!(audio.presented_duration(), frames(29));
    let mut buf = Vec::new();
    file.read_sample(0, 1, &mut buf).unwrap();
    assert_eq!(buf, strip_temporal_delimiters(&fixture().frames[61]));
}
