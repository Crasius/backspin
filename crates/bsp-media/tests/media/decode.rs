//! The AAC decoder, the still recipe and probe over the fixture. No video is decoded here: the
//! still recipe runs on a decoder that decodes nothing ([`Pattern`]); bsp-decode decodes the
//! fixtures on the GPU.

use std::cell::RefCell;
use std::rc::Rc;

use bsp_media::codec::av1::Chroma;
use bsp_media::test_support::{AAC_FRAME, TempDir, fixture, frames, record, write_clip};
use bsp_media::{
    AudioDecoder, Frame, MediaError, RgbaImage, StillDecoder, VideoConfig, filmstrip_with, probe,
    thumbnail_with,
};
use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameRate;

/// A decoder that decodes nothing: each sample's frame is a flat picture of the track's size
/// whose luma names the pts it was sent with, so a still names the sample it shows. It holds the
/// recipe to the contract of `bsp_decode::Decoder`: the header before the first sample and after
/// every flush. `sent` logs every sample's pts.
struct Pattern {
    size: (usize, usize),
    primed: bool,
    ready: Option<i64>,
    sent: Rc<RefCell<Vec<i64>>>,
}

impl Pattern {
    fn new(config: &VideoConfig, sent: &Rc<RefCell<Vec<i64>>>) -> Self {
        let info = config.info();
        let size = (usize::try_from(info.width).unwrap(), usize::try_from(info.height).unwrap());
        Self { size, primed: false, ready: None, sent: Rc::clone(sent) }
    }
}

/// The luma of the frame of sample `pts`.
fn luma(pts: i64) -> u8 {
    u8::try_from(16 + 2 * pts).unwrap()
}

impl StillDecoder for Pattern {
    fn prime(&mut self, header: &[u8]) -> Result<(), MediaError> {
        assert!(!header.is_empty(), "the track's decoder header");
        self.primed = true;
        Ok(())
    }

    fn send(&mut self, _sample: &mut [u8], pts: i64) -> Result<(), MediaError> {
        assert!(self.primed, "a sample before the header");
        self.sent.borrow_mut().push(pts);
        self.ready = Some(pts);
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<Frame>, MediaError> {
        let Some(pts) = self.ready.take() else { return Ok(None) };
        let (width, height) = self.size;
        let chroma = width.div_ceil(2) * height.div_ceil(2);
        let mut data = vec![luma(pts); width * height];
        data.resize(width * height + 2 * chroma, 128);
        Ok(Frame::yuv420(width, height, 8, pts, data))
    }

    fn drain(&mut self) -> Result<Option<Frame>, MediaError> {
        self.receive()
    }

    fn flush(&mut self) -> Result<(), MediaError> {
        self.primed = false;
        self.ready = None;
        Ok(())
    }
}

/// The samples one call of the recipe sent, and its result.
fn sent<T>(
    still: impl FnOnce(&dyn Fn(&VideoConfig) -> Result<Pattern, MediaError>) -> T,
) -> (T, Vec<i64>) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let made = still(&|config| Ok(Pattern::new(config, &log)));
    let samples = log.borrow().clone();
    (made, samples)
}

/// The gray of a flat picture of luma `y` in limited range, rounded down.
fn gray(y: u8) -> u8 {
    u8::try_from((u32::from(y) - 16) * 255 / 219).unwrap()
}

/// The sample a flat still shows, by its gray.
fn shows(image: &RgbaImage, pts: i64) -> bool {
    let expected = gray(luma(pts));
    image.pixels.as_chunks::<4>().0.iter().all(|[r, g, b, a]| {
        [r, g, b].iter().all(|channel| channel.abs_diff(expected) <= 1) && *a == 255
    })
}

#[test]
fn a_thumbnail_decodes_its_keyframe_and_the_frame_itself_only_behind_an_in_point() {
    let dir = TempDir::new("thumbs");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let open = |at: TimeSpan, earliest: TimeSpan, width: u32| {
        sent(|open| thumbnail_with(&path, at, earliest, width, open).unwrap())
    };
    // Frame 30 is a keyframe: one sample.
    let (thumb, samples) = open(frames(30), TimeSpan::ZERO, 160);
    assert_eq!((thumb.width, thumb.height, thumb.pixels.len()), (160, 90, 160 * 90 * 4));
    assert_eq!(samples, [30]);
    assert!(shows(&thumb, 30));
    // Frame 45 shows keyframe 30, one intra frame.
    let (inner, samples) = open(frames(45), TimeSpan::ZERO, 160);
    assert_eq!((samples, &inner), (vec![30], &thumb), "frame 45 shows keyframe 30");
    // An in point at frame 40 cuts keyframe 30 away: the frame itself, from its keyframe on.
    let (cut, samples) = open(frames(45), frames(40), 160);
    assert_eq!(samples, (30..=45).collect::<Vec<i64>>());
    assert!(shows(&cut, 45), "keyframe 30 lies before the in point at frame 40");
    // Past the end clamps to the last frame's keyframe, never larger than the frame.
    let (late, samples) = open(TimeSpan::from_secs(99), TimeSpan::ZERO, 4000);
    assert_eq!((late.width, samples), (320, vec![60]));
}

#[test]
fn a_film_strip_decodes_one_keyframe_per_cell_after_a_flush() {
    let dir = TempDir::new("strip");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    // Six cells over 3 s sit at 0.25 s, 0.75 s, ... and show keyframes 0, 0, 30, 30, 60, 60.
    let (strip, samples) = sent(|open| filmstrip_with(&path, 6, 90, open).unwrap());
    assert_eq!(samples, [0, 30, 60], "each keyframe once");
    assert_eq!(strip.len(), 6);
    assert!(strip.iter().all(|cell| (cell.width, cell.height) == (160, 90)));
    for (cell, key) in strip.iter().zip([0, 0, 30, 30, 60, 60]) {
        assert!(shows(cell, key), "a cell of keyframe {key}");
    }
}

/// A decoder that fails its open or a sample fails the still with its error, nothing else.
#[test]
fn a_decoder_s_failure_is_the_still_s() {
    let dir = TempDir::new("still-fails");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let refused = |_: &VideoConfig| -> Result<Pattern, MediaError> {
        Err(MediaError::VideoDecoder { stage: "open", code: 7 })
    };
    let still = thumbnail_with(&path, frames(30), TimeSpan::ZERO, 160, refused);
    assert!(matches!(still, Err(MediaError::VideoDecoder { stage: "open", code: 7 })));
    assert!(filmstrip_with(&path, 4, 90, refused).is_err());
    let missing = dir.join("missing.mp4");
    let still = thumbnail_with(&missing, TimeSpan::ZERO, TimeSpan::ZERO, 160, refused);
    assert!(matches!(still, Err(MediaError::Io { .. })), "the file's error comes first");
}

#[test]
fn the_fixture_s_sequence_header_names_its_format() {
    let info = fixture().video.as_video().unwrap().config.info();
    assert_eq!((info.width, info.height, info.bit_depth), (320, 180, 8));
    assert_eq!((info.chroma, info.full_range), (Chroma::Yuv420, false));
    assert_eq!(info.color.map(|color| color.matrix), Some(1), "BT.709");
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
