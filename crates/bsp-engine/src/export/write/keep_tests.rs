//! The export that keeps the picture, and the two files a clip's link is made of.
//!
//! In the default test run, on the fixture clips: the packets, the times and the one mixed track
//! of the new file. Ignored, on a clip `ffmpeg` makes with another tone on each of its two sound
//! tracks: what a browser needs of both files, read back by `ffprobe` (moov first, the packets,
//! one track that holds both tones, the codecs' names). The file every browser plays needs the
//! graphics card.

use std::path::{Path, PathBuf};
use std::process::Command;

use bsp_media::codec::names::codecs_of;
use bsp_media::test_support::{self, TempDir, frames, top_level_boxes};
use bsp_media::{AudioDecoder, Mp4File, probe};
use bsp_model::clip::{AudioTrackKind, Trim, VideoCodec};
use bsp_model::settings::{Limit, Picture, RateCap};
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::{Bitrate, FrameRate};

use crate::export::{Control, ExportError, IdleCard, Job, Report, Sound, Video};

fn still() -> ManualClock {
    ManualClock::new(Timestamp::default(), WallTime::default())
}

/// `source` with `video` and its tracks mixed, into `name` beside it.
fn job(source: &Path, name: &str, video: Video) -> Job {
    Job {
        source: source.to_path_buf(),
        destination: source.with_file_name(name),
        range: None,
        video,
        sound: Sound::Mix { bitrate: Bitrate::from_kbps(192), gains: Vec::new() },
        layers: None,
        adapter: None,
    }
}

fn run(job: &Job) -> Report {
    let idle = &mut IdleCard::default();
    crate::export::run(job, idle, &still(), &Control::new(), &mut |_| {}).expect("the export runs")
}

/// Every video sample of the file at `path`, and its tracks' count.
fn picture_of(path: &Path) -> (Vec<Vec<u8>>, usize) {
    let file = Mp4File::open(path).unwrap();
    let video = file.video_track().unwrap();
    let sample = |index| {
        let mut bytes = Vec::new();
        file.read_sample(video, index, &mut bytes).unwrap();
        bytes
    };
    ((0..file.samples(video).len()).map(sample).collect(), file.tracks().len())
}

#[test]
fn the_kept_picture_is_the_clips_bytes_beside_one_mixed_track() {
    let dir = TempDir::new("export-keep");
    let (whole, cut) = (dir.join("whole.mp4"), dir.join("cut.mp4"));
    let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone];
    test_support::write_clip(&whole, &kinds, None);
    // A clip whose picture starts at a keyframe, and a trimmed one with ten hidden frames.
    bsp_media::trim(&whole, &cut, frames(40), frames(69), &[true, true]).unwrap();
    for (source, shown) in [(&whole, 90), (&cut, 30)] {
        let job = job(source, "link.mp4", Video::Keep);
        let report = run(&job);
        assert_eq!((report.frames, report.passes), (shown, 0));
        let (before, after) = (picture_of(source), picture_of(&job.destination));
        assert!(before.0 == after.0, "every packet, byte for byte, the hidden ones too");
        assert_eq!((before.1, after.1), (3, 2), "the video and one sound track");
        let (old, new) = (probe(source).unwrap(), probe(&job.destination).unwrap());
        assert_eq!((new.duration, new.frames), (old.duration, old.frames), "the same frames shown");
        assert_eq!(new.video.map(|video| video.codec), Some(VideoCodec::Av1));
        let boxes = top_level_boxes(&std::fs::read(&job.destination).unwrap());
        assert_eq!(boxes, ["ftyp", "moov", "mdat"]);
    }
}

#[test]
fn a_kept_picture_takes_any_chroma_and_a_part_and_a_cancel_leaves_no_file() {
    let dir = TempDir::new("export-keep-part");
    let full = dir.join("full.mp4");
    test_support::write_full_chroma_clip(&full);
    let job = job(&full, "link.mp4", Video::Keep);
    run(&job);
    assert!(picture_of(&full).0 == picture_of(&job.destination).0, "a 4:4:4 clip stays 4:4:4");

    // Frames 32 to 34: from the keyframe at 30, two of them hidden.
    let range = Some(Trim { start: frames(32), end: frames(34) });
    let part = Job { range, destination: dir.join("part.mp4"), ..job.clone() };
    assert_eq!(run(&part).frames, 3);
    assert_eq!(picture_of(&part.destination).0, picture_of(&full).0[30..35]);
    let made = probe(&part.destination).unwrap();
    assert_eq!((made.duration, made.frames), (frames(3), 3));

    let cancelled = Control::new();
    cancelled.cancel();
    let gone = Job { destination: dir.join("gone.mp4"), ..job };
    let ended =
        crate::export::run(&gone, &mut IdleCard::default(), &still(), &cancelled, &mut |_| {});
    assert!(matches!(ended, Err(ExportError::Cancelled)), "{ended:?}");
    assert!(!gone.destination.exists() && !dir.join("gone.mp4.part").exists());
}

/// The two tones of [`two_tone_clip`], one a sound track.
const TONES: [f64; 2] = [440.0, 1_500.0];

#[expect(clippy::disallowed_methods, reason = "a test waits for its own tool")]
fn tool(name: &str, args: &[&str], path: &Path) -> String {
    let output = Command::new(name).args(args).arg(path).output().expect("ffmpeg on PATH");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{name} on {}: {errors}", path.display());
    String::from_utf8_lossy(&output.stdout).trim().replace('\r', "")
}

/// Two seconds of 1440p at 120 fps with one of [`TONES`] on each of two sound tracks, in
/// `format`'s picture.
fn two_tone_clip(dir: &TempDir, encoder: &str, format: &str) -> PathBuf {
    let path = dir.join(&format!("{encoder}.mp4"));
    let tone = |hz: f64| format!("sine=frequency={hz}:sample_rate=48000:duration=2");
    let [low, high] = TONES.map(tone);
    let picture = "testsrc2=size=2560x1440:rate=120:duration=2";
    let mut args = vec!["-v", "error", "-y"];
    for input in [picture, &low, &high] {
        args.extend(["-f", "lavfi", "-i", input]);
    }
    args.extend(["-map", "0:v", "-map", "1:a", "-map", "2:a", "-c:v", encoder]);
    args.extend(["-preset", "ultrafast", "-bf", "0", "-g", "120", "-pix_fmt", format]);
    if encoder == "libx265" {
        args.extend(["-tag:v", "hvc1", "-x265-params", "log-level=error:bframes=0:open-gop=0"]);
    }
    args.extend(["-c:a", "aac", "-ac", "2", "-movflags", "+faststart"]);
    tool("ffmpeg", &args, &path);
    path
}

/// The hash of every video packet of the file at `path`, as `ffprobe` reads it.
fn packets(path: &Path) -> String {
    let args = ["-v", "error", "-select_streams", "v", "-show_packets", "-show_data_hash", "md5"];
    let show = ["-show_entries", "packet=data_hash", "-of", "csv=p=0"];
    tool("ffprobe", &[&args[..], &show].concat(), path)
}

/// How strongly the one sound track of the file at `path` holds each of [`TONES`] and a tone
/// neither track has (Goertzel, over one second).
fn heard(path: &Path) -> [f64; 3] {
    let file = Mp4File::open(path).unwrap();
    let [track] = file.audio_tracks().collect::<Vec<_>>()[..] else { panic!("one sound track") };
    let spec = file.track(track).unwrap().spec.as_audio().unwrap();
    let mut decoder = AudioDecoder::new(spec).unwrap();
    let (mut left, mut packet, mut pcm) = (Vec::new(), Vec::new(), Vec::new());
    for index in 0..file.samples(track).len() {
        file.read_sample(track, index, &mut packet).unwrap();
        decoder.decode(&packet, &mut pcm).unwrap();
        left.extend(pcm.as_chunks::<2>().0.iter().map(|frame| f64::from(frame[0])));
    }
    let second = &left[2_048..2_048 + 48_000];
    [TONES[0], TONES[1], 3_000.0].map(|hz| {
        let turn = 2.0 * (std::f64::consts::TAU * hz / 48_000.0).cos();
        let (one, two) =
            second.iter().fold((0.0, 0.0), |(one, two), sample| (sample + turn * one - two, one));
        (one * one + two * two - turn * one * two).max(0.0).sqrt() / 24_000.0
    })
}

/// What every browser file must be: moov first, one video and one sound track that holds both
/// tones. The codecs' names come back.
fn assert_browser_file(path: &Path) -> String {
    let boxes = top_level_boxes(&std::fs::read(path).unwrap());
    assert_eq!(boxes, ["ftyp", "moov", "mdat"]);
    let [low, high, neither] = heard(path);
    eprintln!("{}: the tones at {low:.3} and {high:.3}, none at {neither:.5}", path.display());
    assert!(low > 0.05 && high > 0.05 && neither < 0.005, "both tracks' sound");
    let args = ["-v", "error", "-show_entries", "stream=codec_name,profile,codec_tag_string,level"];
    let said = tool("ffprobe", &[&args[..], &["-of", "csv=p=0"]].concat(), path);
    let codecs = codecs_of(&Mp4File::open(path).unwrap()).unwrap();
    eprintln!("{codecs}\n{said}");
    assert_eq!(said.lines().filter(|line| line.contains("aac")).count(), 1);
    codecs
}

#[test]
#[ignore = "tool: ffmpeg, ffprobe"]
fn a_browser_gets_the_clips_own_picture_and_both_sounds_in_one_track() {
    let dir = TempDir::new("export-keep-browser");
    for (encoder, format, codecs) in [
        ("libx264", "yuv420p", "avc1.42C034, mp4a.40.2"),
        ("libx265", "yuv420p10le", "hvc1.2.4.L153.90, mp4a.40.2"),
    ] {
        let source = two_tone_clip(&dir, encoder, format);
        let job = job(&source, "raw.mp4", Video::Keep);
        run(&job);
        assert_eq!(packets(&source).lines().count(), 240);
        assert_eq!(packets(&source), packets(&job.destination), "{encoder}: the same packets");
        assert_eq!(assert_browser_file(&job.destination), codecs);
    }
}

#[test]
#[ignore = "gpu: a D3D11 device, its hardware encoder and decoder; ffmpeg, ffprobe"]
fn a_link_that_plays_everywhere_is_h264_at_1080p60_with_both_sounds_in_one_track() {
    let dir = TempDir::new("export-everywhere-browser");
    let source = two_tone_clip(&dir, "libx264", "yuv420p");
    let video = Video::Preset {
        codec: VideoCodec::H264,
        limit: Limit::Bitrate(Bitrate::from_mbps(8)),
        picture: Picture::P1080,
        frame_rate: RateCap::Fps60,
    };
    let job = job(&source, "everywhere.mp4", video);
    run(&job);
    let made = probe(&job.destination).unwrap();
    let shape = made.video.unwrap();
    assert_eq!((shape.codec, shape.width, shape.height), (VideoCodec::H264, 1920, 1080));
    assert_eq!((shape.frame_rate, shape.hdr), (FrameRate::fps(60), false));
    assert_eq!(made.duration, TimeSpan::from_secs(2));
    let codecs = assert_browser_file(&job.destination);
    assert!(codecs.starts_with("avc1.") && codecs.ends_with(", mp4a.40.2"), "{codecs}");
}
