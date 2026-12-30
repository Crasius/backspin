//! The AAC decoder, the still recipe and probe over the fixture. No video is decoded here:
//! bsp-decode decodes the fixtures on the GPU.

use bsp_media::still::{self, Fit, Shown};
use bsp_media::test_support::{AAC_FRAME, TempDir, fixture, frames, record, write_clip};
use bsp_media::{AudioDecoder, Mp4File, probe};
use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameRate;

#[test]
fn a_still_shows_its_keyframe_and_the_frame_itself_only_behind_an_in_point() {
    let dir = TempDir::new("stills");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let file = Mp4File::open(&path).unwrap();
    let shown = |at: TimeSpan, earliest: TimeSpan| still::shown(&file, at, earliest).unwrap();
    // Frame 30 is a keyframe: one intra frame, for it and for those after it.
    let key = Shown { key: 30, frame: 30 };
    assert_eq!(shown(frames(30), TimeSpan::ZERO), key);
    assert_eq!(shown(frames(45), TimeSpan::ZERO), key);
    // An in point at frame 40 cuts keyframe 30 away: the frame itself, from its keyframe on.
    assert_eq!(shown(frames(45), frames(40)), Shown { key: 30, frame: 45 });
    // Past the end stands the last frame's keyframe.
    assert_eq!(shown(TimeSpan::from_secs(99), TimeSpan::ZERO), Shown { key: 60, frame: 60 });
}

#[test]
fn a_film_strip_names_the_keyframe_under_each_cell() {
    let dir = TempDir::new("strip");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let file = Mp4File::open(&path).unwrap();
    // Six cells over 3 s sit at 0.25 s, 0.75 s, ...
    assert_eq!(still::strip(&file, 6).unwrap(), [0, 0, 30, 30, 60, 60]);
    assert_eq!(still::strip(&file, 0).unwrap(), Vec::<usize>::new());
}

#[test]
fn a_small_picture_keeps_its_shape_and_never_grows() {
    assert_eq!(Fit::Width(160).of((320, 180)), (160, 90));
    assert_eq!(Fit::Height(90).of((2560, 1440)), (160, 90));
    assert_eq!(Fit::Width(4000).of((320, 180)), (320, 180), "never larger than the frame");
    assert_eq!(Fit::Width(0).of((320, 180)), (1, 1), "never without a pixel");
}

#[test]
fn aac_frames_decode_to_the_fixture_sine() {
    let fx = fixture();
    let spec = fx.audio.as_audio().unwrap();
    let mut decoder = AudioDecoder::new(spec).unwrap();
    assert_eq!((decoder.channels(), decoder.sample_rate()), (2, 48_000));
    let mut out = Vec::new();
    for (i, packet) in fx.aac.iter().enumerate().take(20) {
        let count = decoder.decode(packet, &mut out).unwrap();
        assert_eq!((count, out.len()), (1024, 2048), "packet {i}");
    }
    // A 1 kHz sine: about 42.7 zero crossings per 1024 samples. The mono source peaks at 1/8 and
    // is upmixed to stereo at -3 dB: FFmpeg's own decoder gives 0.0897 for this frame too.
    let left: Vec<f32> = out.iter().step_by(2).copied().collect();
    let crossings = left.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
    assert!((40..=45).contains(&crossings), "{crossings}");
    let peak = left.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    assert!((0.088..0.092).contains(&peak), "{peak}");
    decoder.reset();
    assert_eq!(decoder.decode(&fx.aac[20], &mut out).unwrap(), usize::try_from(AAC_FRAME).unwrap());
}

#[test]
fn probe_reports_the_clip_and_the_recording() {
    let dir = TempDir::new("probe");
    let (clip, rec) = (dir.join("clip.mp4"), dir.join("rec.mp4"));
    write_clip(&clip, &[AudioTrackKind::Game], None);
    record(&rec);
    let probed = probe(&clip).unwrap();
    assert_eq!((probed.duration, probed.frames), (TimeSpan::from_secs(3), 90));
    assert!(!probed.fragmented && !probed.truncated);
    let video = probed.video.unwrap();
    assert_eq!((video.codec, video.width, video.height), (VideoCodec::Av1, 320, 180));
    assert_eq!((video.frame_rate, video.hdr), (FrameRate::fps(30), false));
    assert!(video.bitrate.as_bps() > 100_000, "{:?}", video.bitrate);
    assert_eq!(probed.audio.len(), 1);
    let audio = probed.audio[0];
    assert_eq!((audio.kind, audio.sample_rate, audio.channels), (AudioTrackKind::Game, 48_000, 2));
    assert_eq!(probed.size.as_bytes(), std::fs::metadata(&clip).unwrap().len());
    let recording = probe(&rec).unwrap();
    assert!(recording.fragmented && recording.frames == 90);
    assert!(probe(&dir.join("missing.mp4")).is_err());
}
