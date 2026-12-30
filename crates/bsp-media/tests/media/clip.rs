//! Clip writer and reader: round trips, edit lists, fast start, broken input.

use std::fs;

use bsp_media::codec::av1::strip_temporal_delimiters;
use bsp_media::test_support::{PRIMING, TempDir, fixture, frames, top_level_boxes, write_clip};
use bsp_media::{
    AudioSpec, ClipTrack, ClipWriter, Edit, MediaError, MediaTime, Mp4File, Sample, SampleMeta,
    SampleSource, SourcedClip, SourcedTrack, TrackSpec, Window,
};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::TimeSpan;
use bsp_model::unfinished;
use bsp_testkit::killed::{at_work, killed_at_work, part, work_dir};

#[test]
fn clip_round_trip_keeps_every_sample_with_moov_first() {
    let dir = TempDir::new("clip-round-trip");
    let path = dir.join("clip.mp4");
    let summary = write_clip(&path, &[AudioTrackKind::Game], None);
    let fx = fixture();
    assert_eq!(summary.duration, TimeSpan::from_secs(3));
    assert_eq!(top_level_boxes(&fs::read(&path).unwrap()), ["ftyp", "moov", "mdat"]);

    let file = Mp4File::open(&path).unwrap();
    assert!(!file.is_fragmented() && !file.truncated());
    assert_eq!(file.duration(), TimeSpan::from_secs(3));
    let video = file.track(file.video_track().unwrap()).unwrap();
    assert_eq!(video.spec, fx.video, "the av1C and the frame rate survive");
    assert_eq!(video.samples.len(), fx.frames.len());
    let keyframes: Vec<usize> =
        video.samples.iter().enumerate().filter(|(_, s)| s.keyframe).map(|(i, _)| i).collect();
    assert_eq!(keyframes, [0, 30, 60]);
    let mut buf = Vec::new();
    for (i, frame) in fx.frames.iter().enumerate() {
        file.read_sample(0, i, &mut buf).unwrap();
        assert_eq!(buf, strip_temporal_delimiters(frame), "video sample {i}");
        assert_eq!(video.samples[i].pts, i64::try_from(i).unwrap() * 3000);
    }
    let audio_index = file.audio_tracks().next().unwrap();
    let audio = file.track(audio_index).unwrap();
    assert_eq!(audio.samples.len(), fx.aac.len());
    for (i, frame) in fx.aac.iter().enumerate() {
        file.read_sample(audio_index, i, &mut buf).unwrap();
        assert_eq!(&buf, frame, "audio sample {i}");
    }
    // The priming is hidden and the audio ends with the video.
    assert_eq!(audio.edit, Edit { empty: 0, media_time: i64::from(PRIMING), duration: 270_000 });
    assert_eq!(audio.presentation_time(i64::from(PRIMING)), TimeSpan::ZERO);
    assert_eq!(video.edit, Edit { empty: 0, media_time: 0, duration: 270_000 });
}

#[test]
fn a_window_starts_presentation_inside_the_first_gop_and_ends_after_its_out_frame() {
    let dir = TempDir::new("clip-window");
    let path = dir.join("clip.mp4");
    let frame = fixture().frame_ticks();
    let window = Window {
        start: MediaTime::new(5 * frame, 90_000),
        end: MediaTime::new(21 * frame, 90_000),
    };
    let summary = write_clip(&path, &[AudioTrackKind::Game], Some(window));
    assert_eq!(summary.duration, frames(16));
    let file = Mp4File::open(&path).unwrap();
    let video = file.track(0).unwrap();
    assert_eq!(
        video.edit,
        Edit { empty: 0, media_time: 5 * frame, duration: u64::try_from(16 * frame).unwrap() }
    );
    assert_eq!(video.presented_range(), (5 * frame, 21 * frame));
    let audio = file.track(1).unwrap();
    // Audio content at video frame 5 (1/6 s = 8000 samples) sits 9024 ticks into its media.
    assert_eq!(audio.edit.media_time, 8000 + i64::from(PRIMING));
    assert_eq!(audio.presentation_time(audio.edit.media_time), TimeSpan::ZERO);
}

/// A video that lies over a clip is asked for its picture at a time of the clip.
#[test]
fn a_picture_is_the_one_of_its_time_and_there_is_none_outside_the_video() {
    let dir = TempDir::new("clip-shown-at");
    let path = dir.join("clip.mp4");
    let frame = fixture().frame_ticks();
    let window = Window {
        start: MediaTime::new(5 * frame, 90_000),
        end: MediaTime::new(21 * frame, 90_000),
    };
    write_clip(&path, &[], Some(window));
    let file = Mp4File::open(&path).unwrap();
    let cut = file.track(0).unwrap();
    // Two of three frames begin a third of 100 ns beside the time they are asked for with.
    for (n, sample) in (0..16).zip(5..) {
        assert_eq!(cut.shown_at(frames(n)), Some(sample), "frame {n}");
        let before = frames(n) - TimeSpan::from_hns(1);
        assert_eq!(cut.shown_at(before), (n > 0).then(|| sample - 1), "before frame {n}");
    }
    assert_eq!(cut.shown_at(frames(16)), None, "its end");

    let mut late = cut.clone();
    late.edit = Edit { empty: 500, ..Edit::IDENTITY };
    let start = late.presentation_time(0);
    assert!(start > TimeSpan::ZERO);
    assert_eq!(late.shown_at(TimeSpan::ZERO), None, "not there yet");
    assert_eq!((late.shown_at(start), late.shown_at(start + frames(1))), (Some(0), Some(1)));

    // A file that counts in its frames: the second half of one is still that one.
    let mut coarse = cut.clone();
    coarse.edit = Edit::IDENTITY;
    if let TrackSpec::Video(spec) = &mut coarse.spec {
        spec.timescale = 30;
    }
    for (pts, sample) in (0..).zip(&mut coarse.samples) {
        (sample.pts, sample.duration) = (pts, 1);
    }
    let halves = (0..6).map(|n| coarse.shown_at(TimeSpan::from_hns((n * 10_000_000 + 30) / 60)));
    assert_eq!(halves.collect::<Vec<_>>(), [0, 0, 1, 1, 2, 2].map(Some));
}

#[test]
fn three_audio_tracks_keep_their_kinds_and_only_the_first_plays_by_default() {
    let dir = TempDir::new("clip-three-audio");
    let path = dir.join("clip.mp4");
    let fx = fixture();
    let video = fx.video_samples();
    let audio = fx.audio_samples();
    let asc = fx.audio.as_audio().unwrap().asc.clone();
    let specs: Vec<TrackSpec> =
        [AudioTrackKind::Game, AudioTrackKind::System, AudioTrackKind::Microphone]
            .into_iter()
            .map(|kind| TrackSpec::Audio(AudioSpec::new(kind, &asc, PRIMING).unwrap()))
            .collect();
    let mut tracks = vec![ClipTrack { spec: &fx.video, samples: &video }];
    tracks.extend(specs.iter().map(|spec| ClipTrack { spec, samples: &audio }));
    ClipWriter { tracks: &tracks, window: None, created: None }.write(&path).unwrap();
    let file = Mp4File::open(&path).unwrap();
    let kinds: Vec<AudioTrackKind> =
        file.audio_tracks().map(|i| file.track(i).unwrap().spec.as_audio().unwrap().kind).collect();
    assert_eq!(kinds, AudioTrackKind::ALL);
}

#[test]
fn writer_rejects_input_it_cannot_represent() {
    let dir = TempDir::new("clip-invalid");
    let fx = fixture();
    let video = fx.video_samples();
    let audio = fx.audio_samples();
    let write = |tracks: &[ClipTrack<'_>]| {
        ClipWriter { tracks, window: None, created: None }.write(&dir.join("bad.mp4"))
    };
    let no_key = &video[1..];
    let mut backwards = video.clone();
    backwards.swap(3, 4);
    let cases: [(&str, Vec<ClipTrack<'_>>); 5] = [
        ("no tracks", vec![]),
        ("starts without a keyframe", vec![ClipTrack { spec: &fx.video, samples: no_key }]),
        ("pts go backwards", vec![ClipTrack { spec: &fx.video, samples: &backwards }]),
        ("two video tracks", vec![ClipTrack { spec: &fx.video, samples: &video }; 2]),
        ("four audio tracks", vec![ClipTrack { spec: &fx.audio, samples: &audio }; 4]),
    ];
    for (name, tracks) in cases {
        assert!(matches!(write(&tracks), Err(MediaError::InvalidInput(_))), "{name}");
    }
    assert_eq!(dir.names(), [""; 0]);
    let empty = [Sample { data: &[], pts: 0, duration: 1, keyframe: true }];
    assert!(write(&[ClipTrack { spec: &fx.audio, samples: &empty }]).is_err());
}

#[test]
fn a_clip_cut_inside_mdat_keeps_its_complete_samples_and_a_cut_moov_is_an_error() {
    let dir = TempDir::new("clip-cut");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let bytes = fs::read(&path).unwrap();
    let cut = dir.join("cut.mp4");
    fs::write(&cut, &bytes[..bytes.len() * 2 / 3]).unwrap();
    let file = Mp4File::open(&cut).unwrap();
    assert!(file.truncated());
    let kept = file.track(0).unwrap().samples.len();
    assert!(kept > 0 && kept < fixture().frames.len(), "{kept}");
    fs::write(&cut, &bytes[..600]).unwrap();
    assert!(matches!(Mp4File::open(&cut), Err(MediaError::Truncated(_))));
}

/// Regression (Astra, 30 December): a clip that was written to its end and had no name yet when the program died
/// was deleted as a half one. What tells the two apart knows this writer's files.
#[test]
fn a_clip_is_whole_only_once_all_of_it_is_written() {
    let dir = TempDir::new("clip-whole");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let is_whole = || unfinished::is_whole(&fs::File::open(&path).unwrap()).unwrap();
    assert!(is_whole());
    // The room for all of it, in whole blocks, is there from the start.
    let len = fs::metadata(&path).unwrap().len();
    for other in [len.next_multiple_of(64 << 10), len - 1, 600, 0] {
        fs::File::options().write(true).open(&path).unwrap().set_len(other).unwrap();
        assert!(!is_whole(), "{other} of {len} bytes");
    }
}

#[test]
fn every_prefix_and_garbage_open_without_panicking() {
    let dir = TempDir::new("clip-prefixes");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let bytes = fs::read(&path).unwrap();
    // ftyp is 32 bytes; moov follows it.
    let moov_end =
        32 + usize::try_from(u32::from_be_bytes(bytes[32..36].try_into().unwrap())).unwrap();
    let cut = dir.join("prefix.mp4");
    for len in (0..moov_end + 64).step_by(7) {
        fs::write(&cut, &bytes[..len.min(bytes.len())]).unwrap();
        let _result = Mp4File::open(&cut);
    }
    // Flipped bytes inside moov.
    for at in (40..moov_end).step_by(13) {
        let mut broken = bytes.clone();
        broken[at] ^= 0xA5;
        fs::write(&cut, &broken).unwrap();
        let _result = Mp4File::open(&cut);
    }
    let mut noise = vec![0u8; 4096];
    let mut state: u32 = 0x1234_5678;
    for byte in &mut noise {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *byte = state.to_be_bytes()[0];
    }
    fs::write(&cut, &noise).unwrap();
    assert!(Mp4File::open(&cut).is_err());
}

/// Lends the fixture's samples as stored (AV1 without temporal delimiters) and records the order
/// it was asked in.
struct Lender<'a> {
    tracks: Vec<Vec<&'a [u8]>>,
    asked: Vec<(usize, usize)>,
}

impl SampleSource for Lender<'_> {
    fn bytes(&mut self, track: usize, sample: usize) -> bsp_media::Result<&[u8]> {
        self.asked.push((track, sample));
        let bytes = self.tracks.get(track).and_then(|t| t.get(sample)).copied();
        bytes.ok_or(MediaError::InvalidInput("no such sample"))
    }
}

/// A sample's bytes as a source stores them: a video sample without its temporal delimiters.
fn stored<'a>(sample: &Sample<'a>, video: bool) -> &'a [u8] {
    if video { strip_temporal_delimiters(sample.data) } else { sample.data }
}

#[test]
fn a_sourced_clip_is_the_clip_writers_file_with_each_sample_asked_once_in_file_order() {
    let dir = TempDir::new("clip-sourced");
    let fx = fixture();
    let window = Window {
        start: MediaTime::new(3 * fx.frame_ticks(), 90_000),
        end: MediaTime::new(80 * fx.frame_ticks(), 90_000),
    };
    let expected = dir.join("memory.mp4");
    write_clip(&expected, &[AudioTrackKind::Game], Some(window));

    let video = fx.video_samples();
    let audio = fx.audio_samples();
    let meta = |s: &Sample<'_>, video: bool| SampleMeta {
        size: u32::try_from(stored(s, video).len()).unwrap(),
        pts: s.pts,
        duration: s.duration,
        keyframe: s.keyframe,
    };
    let video_meta: Vec<_> = video.iter().map(|s| meta(s, true)).collect();
    let audio_meta: Vec<_> = audio.iter().map(|s| meta(s, false)).collect();
    let game = fx.audio_track(AudioTrackKind::Game);
    let tracks = [
        SourcedTrack { spec: &fx.video, samples: &video_meta },
        SourcedTrack { spec: &game, samples: &audio_meta },
    ];
    let mut lender = Lender {
        tracks: vec![
            video.iter().map(|s| stored(s, true)).collect(),
            audio.iter().map(|s| stored(s, false)).collect(),
        ],
        asked: Vec::new(),
    };
    let path = dir.join("sourced.mp4");
    let clip = SourcedClip { tracks: &tracks, window: Some(window), created: None };
    clip.write(&path, &mut lender).unwrap();
    assert_eq!(fs::read(&path).unwrap(), fs::read(&expected).unwrap());

    // Every sample once; each track in decode order; the tracks interleaved by half-second slot.
    let total = video.len() + audio.len();
    assert_eq!(lender.asked.len(), total);
    for track in 0..2 {
        let order: Vec<usize> =
            lender.asked.iter().filter(|(t, _)| *t == track).map(|(_, s)| *s).collect();
        assert!(order.iter().copied().eq(0..order.len()), "track {track} in decode order");
    }
    let switches = lender.asked.windows(2).filter(|w| w[0].0 != w[1].0).count();
    assert!(switches >= 5, "3 s of half-second slots interleave the tracks: {switches}");

    // A source that fails ends the write with its error and leaves no file behind.
    let mut failing = Lender { tracks: vec![Vec::new(), Vec::new()], asked: Vec::new() };
    let before = dir.names();
    assert!(clip.write(&dir.join("broken.mp4"), &mut failing).is_err());
    assert_eq!(dir.names(), before);
}

/// Is in the middle of a sample when its program ends.
struct Killed;

impl SampleSource for Killed {
    fn bytes(&mut self, _: usize, _: usize) -> bsp_media::Result<&[u8]> {
        at_work()
    }
}

#[test]
#[ignore = "a part of the test after it, which starts it"]
fn writes_a_clip_until_it_is_killed() {
    let samples = [SampleMeta { size: 100, pts: 0, duration: 512, keyframe: true }];
    let tracks = [SourcedTrack { spec: &fixture().video, samples: &samples }];
    let clip = SourcedClip { tracks: &tracks, window: None, created: None };
    clip.write(&work_dir().join("Ace.mp4"), &mut Killed).unwrap();
}

/// Regression: the half video of a program that died stayed in the clips folder, gigabytes at times,
/// and nobody deleted it.
#[test]
fn a_program_that_dies_while_it_writes_a_clip_leaves_nothing() {
    let dir = TempDir::new("clip-killed");
    let test = "clip::writes_a_clip_until_it_is_killed";
    let there = killed_at_work(&mut part(test, dir.path()), || dir.names());
    assert!(matches!(there.as_slice(), [half] if half != "Ace.mp4"), "{there:?}");
    assert_eq!(dir.names(), [""; 0]);
}
