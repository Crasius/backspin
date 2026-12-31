//! The composed video on generated clips only: its sound without a graphics card, the whole file
//! with one (ignored by default, as every test that opens an encoder).

use std::path::Path;

use bsp_audio::{CHANNELS, SAMPLE_RATE};
use bsp_media::test_support::{self, FPS, TempDir, frames};
use bsp_media::{AudioDecoder, Mp4File};
use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::media_job::{ComposeCover, ComposeJob, ComposePart};
use bsp_model::time::{ManualClock, WallTime};
use bsp_model::units::FrameRate;

use super::*;
use crate::export::source::AudioPlan;
use crate::export::tests::Stepping;

fn still() -> ManualClock {
    ManualClock::new(Timestamp::default(), WallTime::default())
}

fn part(video: &Path, from: i64, to: i64) -> ComposePart {
    ComposePart { video: video.to_path_buf(), from: frames(from), to: frames(to) }
}

/// The left channel `packets` decode to.
fn heard(spec: &TrackSpec, packets: impl Iterator<Item = Vec<u8>>) -> Vec<f32> {
    let mut decoder = AudioDecoder::new(spec.as_audio().unwrap()).unwrap();
    let (mut sound, mut frame) = (Vec::new(), Vec::new());
    for packet in packets {
        decoder.decode(&packet, &mut frame).unwrap();
        sound.extend(frame.iter().step_by(CHANNELS));
    }
    sound
}

fn heard_of(sound: &Mixed) -> Vec<f32> {
    heard(&sound.spec, (0..).map_while(|at| sound.packet(at)).map(<[u8]>::to_vec))
}

/// The first sound track of the clip at `path` from its first presented sample.
fn heard_in(path: &Path) -> Vec<f32> {
    let clip = Clip::open(path, None).unwrap();
    let AudioPlan { track, spec, samples, .. } = clip.audio(&[]).remove(0);
    let packets = (0..samples.len()).map(|at| {
        let mut bytes = Vec::new();
        clip.file.read_sample(track, at, &mut bytes).unwrap();
        bytes
    });
    let hidden = spec.as_audio().unwrap().priming as usize;
    heard(&spec, packets).split_off(hidden)
}

/// The mean difference of `sound` and `wanted`.
fn off_by(sound: &[f32], wanted: &[f32]) -> f32 {
    assert_eq!(sound.len(), wanted.len());
    let sum: f32 = sound.iter().zip(wanted).map(|(a, b)| (a - b).abs()).sum();
    #[expect(clippy::cast_precision_loss, reason = "a second of samples")]
    let mean = sum / sound.len().max(1) as f32;
    mean
}

fn loudest(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |most, sample| most.max(sample.abs()))
}

const SECOND: usize = SAMPLE_RATE as usize;

#[test]
fn each_parts_sound_lies_under_its_frames_and_what_a_clip_lacks_is_silent() {
    let dir = TempDir::new("compose-sound");
    let (both, game) = (dir.join("both.mp4"), dir.join("game.mp4"));
    let (a, b) = (AudioTrackKind::Game, AudioTrackKind::Microphone);
    test_support::write_clip(&both, &[a, b], None);
    test_support::write_clip(&game, &[a], None);
    // A second of cover, a second and a half of the first clip, a second of the other one.
    let jobs = [part(&both, 15, 60), part(&game, 45, 75)];
    let mut at = FPS as usize;
    let mut pieces = Vec::new();
    let mut places = Vec::new();
    for job in &jobs {
        let clip = open(job).unwrap().unwrap();
        let pick = Pick::every(clip.frames());
        places.push(Place { first: at, frames: pick.frames() });
        at += pick.frames();
        pieces.push(Piece { job, clip, pick });
    }
    assert_eq!(at, 105, "the parts end before the frame they name");
    let rate = FrameRate::fps(FPS);
    let half = TimeSpan::from_millis(500);
    let read = |kept: Option<&[AudioTrackKind]>| {
        sound::read((&pieces, &places, at), (kept, half, rate), &Control::new()).unwrap()
    };
    let tracks = read(None);
    let kinds = |tracks: &[Mixed]| -> Vec<_> {
        tracks.iter().map(|track| track.spec.as_audio().unwrap().kind).collect()
    };
    assert_eq!(kinds(&tracks), [a, b]);
    assert_eq!(kinds(&read(Some(&[b]))), [b], "only what was asked for");

    let own = heard_in(&both);
    assert!(loudest(&own) > 0.05, "the fixture's tone");
    let (sound, voice) = (heard_of(&tracks[0]), heard_of(&tracks[1]));
    // A codec's echo reaches a few samples over an edge.
    let near = 2_048;
    for track in [&sound, &voice] {
        assert!(loudest(&track[..SECOND - near]) < 0.01, "silence under the cover");
        // The first part from the clip's half second on.
        let (from, to) = (SECOND + near, 2 * SECOND);
        let off = off_by(&track[from..to], &own[from - SECOND / 2..to - SECOND / 2]);
        assert!(off < 0.02, "the clip's own sound at its place: off by {off}");
    }
    let second = 5 * SECOND / 2;
    let off =
        off_by(&sound[second + near..second + SECOND / 2], &own[3 * SECOND / 2 + near..2 * SECOND]);
    assert!(off < 0.02, "the second part's own sound: off by {off}");
    assert!(loudest(&voice[second + near..]) < 0.01, "no microphone in the second clip");
    let end = second + SECOND;
    let quarter = loudest(&sound[end - SECOND / 4 - 480..end - SECOND / 4 + 480]);
    assert!(quarter < loudest(&own) * 0.65, "half way out: {quarter}");
    assert!(loudest(&sound[end - 200..end]) < 0.01, "out at the end");
}

#[test]
fn a_clip_with_only_a_microphone_gives_a_silent_video_when_the_microphone_is_left_out() {
    let dir = TempDir::new("compose-silent");
    let clip = dir.join("voice.mp4");
    test_support::write_clip(&clip, &[AudioTrackKind::Microphone], None);
    let job = part(&clip, 0, 30);
    let clip = open(&job).unwrap().unwrap();
    let pick = Pick::every(clip.frames());
    let places = [Place { first: 0, frames: pick.frames() }];
    let pieces = [Piece { job: &job, clip, pick }];
    let count_kept = |kept: Option<&[AudioTrackKind]>| {
        let asked = (kept, TimeSpan::ZERO, FrameRate::fps(FPS));
        sound::read((&pieces, &places, 30), asked, &Control::new()).unwrap().len()
    };
    assert_eq!(count_kept(None), 1, "nobody left anything out");
    assert_eq!(count_kept(Some(&[])), 0, "what is left of the clip's tracks");
    assert_eq!(count_kept(Some(&[AudioTrackKind::Game])), 0, "a track the clip has not");
}

#[test]
fn a_part_outside_its_clip_is_none_and_no_part_makes_no_file() {
    let dir = TempDir::new("compose-outside");
    let clip = dir.join("clip.mp4");
    test_support::write_clip(&clip, &[AudioTrackKind::Game], None);
    assert!(open(&part(&clip, 90, 120)).unwrap().is_none(), "behind the end");
    assert!(open(&part(&clip, -30, 0)).unwrap().is_none(), "before the start");
    let whole = open(&part(&clip, -30, 300)).unwrap().unwrap();
    assert_eq!(whole.frames(), test_support::FRAMES);
    let job = ComposeJob {
        destination: dir.join("made.mp4"),
        parts: vec![part(&clip, 90, 120)],
        cover: None,
        tracks: None,
        fade_out: TimeSpan::ZERO,
    };
    let watch = (&still() as &dyn Clock, &Control::new());
    let failed = run(&job, None, watch, &mut |_| {}).unwrap_err();
    assert!(matches!(failed, ExportError::Picture(_)), "{failed}");
    assert!(!job.destination.exists());
}

/// The mean luma of frame `frame` of the clip at `path`, on the card's own decoder.
fn brightness(path: &Path, frame: i64) -> f32 {
    let gpu = bsp_decode::Gpu::of(bsp_gpu::AdapterChoice::of_setting(None)).unwrap();
    let at = frames(frame);
    let picture = bsp_decode::stills::thumbnail_on(&gpu, path, at, at, 64).unwrap();
    let sum: u32 = picture.pixels.iter().map(|value| u32::from(*value)).sum();
    #[expect(clippy::cast_precision_loss, reason = "a small picture")]
    let mean = sum as f32 / picture.pixels.len() as f32;
    mean
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter, its hardware encoder and decoder"]
fn parts_of_clips_of_every_codec_become_one_video_behind_its_cover() {
    let dir = TempDir::new("compose-whole");
    let [av1, hevc, h264] = ["av1.mp4", "hevc.mp4", "h264.mp4"].map(|name| dir.join(name));
    test_support::write_clip(&av1, &[AudioTrackKind::Game, AudioTrackKind::Microphone], None);
    test_support::write_nal_clip(&hevc, VideoCodec::Hevc);
    test_support::write_nal_clip(&h264, VideoCodec::H264);
    // A white cover of another size.
    let cover = dir.join("cover.jpg");
    let stamp = bsp_store::library::picture::Stamp {
        moment: bsp_store::library::picture::Moment {
            at: TimeSpan::ZERO,
            earliest: TimeSpan::ZERO,
        },
        video_bytes: 0,
    };
    let white = vec![255u8; 640 * 480 * 4];
    let jpeg = bsp_store::library::picture::encode(640, 480, &white, stamp).unwrap();
    std::fs::write(&cover, jpeg).unwrap();
    let job = ComposeJob {
        destination: dir.join("made.mp4"),
        parts: vec![
            part(&av1, 35, 75),
            part(&hevc, 5, 35),
            part(&av1, 200, 300),
            part(&h264, 0, 30),
            part(&av1, 0, 20),
        ],
        cover: Some(ComposeCover { picture: cover, length: TimeSpan::from_secs(1) }),
        tracks: None,
        fade_out: TimeSpan::from_millis(500),
    };
    let mut steps = Vec::new();
    let clock = Stepping(still());
    let made = run(&job, None, (&clock, &Control::new()), &mut |done| steps.push(done)).unwrap();
    assert_eq!(made.duration, frames(30 + 40 + 30 + 30 + 20));
    assert_eq!((made.video.width, made.video.height), (320, 180));
    assert_eq!(made.video.codec, VideoCodec::Av1, "what most of the time has");
    assert_eq!(made.tracks, [AudioTrackKind::Game, AudioTrackKind::Microphone]);
    let at: Vec<_> = made.parts.iter().map(|part| part.map(|part| (part.at, part.from))).collect();
    let placed = |at, from| Some((frames(at), frames(from)));
    assert_eq!(at, [placed(30, 35), placed(70, 5), None, placed(100, 0), placed(130, 0)]);
    assert!(steps.is_sorted() && steps.last() == Some(&WHOLE), "{steps:?}");

    let file = Mp4File::open(&job.destination).unwrap();
    assert_eq!(file.tracks().len(), 3);
    assert_eq!(file.samples(0).len(), 150);
    assert!(brightness(&job.destination, 0) > 180.0, "the cover is the first picture");
    let own = brightness(&av1, 40);
    let new = brightness(&job.destination, 35);
    assert!((own - new).abs() < 6.0, "the part's frame at its place: {own} and {new}");
    assert!(brightness(&job.destination, 149) < brightness(&av1, 19) * 0.6, "it goes dark");

    // Without any of its tracks it is a video without sound.
    let silent = ComposeJob {
        destination: dir.join("silent.mp4"),
        parts: vec![part(&av1, 0, 20)],
        cover: None,
        tracks: Some(Vec::new()),
        fade_out: TimeSpan::ZERO,
    };
    let made = run(&silent, None, (&clock, &Control::new()), &mut |_| {}).unwrap();
    assert_eq!((made.duration, made.tracks), (frames(20), Vec::new()));
    assert_eq!(Mp4File::open(&silent.destination).unwrap().tracks().len(), 1, "the picture");
    std::fs::remove_file(&silent.destination).unwrap();

    // Cancelled on its way, it leaves nothing behind.
    let control = Control::new();
    let job = ComposeJob { destination: dir.join("none.mp4"), ..job };
    let ended = run(&job, None, (&clock, &control), &mut |done| {
        if done > 0 {
            control.cancel();
        }
    });
    assert!(matches!(ended, Err(ExportError::Cancelled)), "{ended:?}");
    let left = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(left, 5, "three clips, a cover and the finished video");
}
