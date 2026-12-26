//! The export end to end, on pattern clips and made-up input only (`bsp_media::test_support`,
//! `bsp_input::synthetic`): never a clip of the user's.
//!
//! Without a graphics card, in the default test run:
//! - [`the_decode_thread_hands_on_each_frame_the_pick_shows_from_the_keyframe_before_the_part`]
//!   runs the decoder's thread on `bsp_decode`'s pattern backend, which decodes nothing and checks
//!   the decode contract: the cut, the pick, a second pass on the same decoder, and a 4:4:4 clip.
//! - [`a_clip_the_graphics_card_does_not_decode_fails_with_the_decoders_refusal`] holds each
//!   refusal at the decoder's open as the export's failure and cause.
//! - [`a_mixed_track_holds_each_kept_track_at_its_gain_from_the_parts_first_sample`]: the mix
//!   on the fixture's two sine tracks, decoded again and held against the clip's own sound.
//! - [`the_written_file_holds_the_part_to_the_frame_and_a_mixed_track_that_hides_nothing`] and
//!   [`a_cut_writes_frames_of_one_length_and_a_cancel_leaves_no_file`]: the file a pass and the
//!   sound become, read back with `bsp_media`'s parser. The encoder is stood in for by the
//!   fixture's own AV1 frames in the spool.
//!
//! With one (a D3D11 device, its vendor's hardware encoder and decoder), ignored by default;
//! they open no window, and every frame they read back is decoded by the GPU's own decoder
//!:
//! - [`an_exported_clip_holds_the_overlay_at_its_places_and_the_clips_own_sound`]: "Save with
//!   overlay". The exported file is decoded again and three of its frames are held against the
//!   clip's own frames with the overlay painted on them, inside each part and outside both; the
//!   audio samples are the clip's, byte for byte, at the clip's times.
//! - [`every_shipped_preset_exports_in_every_codec_the_card_offers`]: one export per codec and
//!   shipped preset from a 1440p clip at 120 fps, the result probed and its first frame held
//!   against the clip's, scaled.
//! - [`a_full_chroma_clip_exports_with_a_preset_as_420`]: a 4:4:4 clip through a preset in every
//!   codec, `ffprobe` reading 4:2:0, its first frame's luma and chroma held against the clip's.
//! - [`an_exported_part_holds_its_frames_to_the_frame`]: a part of the clip, each frame of the
//!   result nearest to the clip's frame at its place, not to a neighbour.
//! - [`export_speed_against_real_time`]: the export's speed. It makes its own 1440p pattern clip
//!   with the export's encoder and exports it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use bsp_decode::{RuntimeState, test_support as decode_support};
use bsp_input::synthetic;
use bsp_media::test_support::{self, AAC_FRAME, TempDir, fixture, frames};
use bsp_media::{
    AudioDecoder, MediaError, Mp4File, SampleMeta, SampleSource, SourcedClip, SourcedTrack, Track,
};
use bsp_model::clip::overlay::{
    CapCell, CapKey, CapPlace, KeyPos, KeysPreset, KeysStyle, MousePreset, MouseStyle, Place,
};
use bsp_model::clip::{AudioTrackKind, InputOverlay, Trim, VideoCodec};
use bsp_model::settings::{ExportPreset, Limit, Plan, RateControl};
use bsp_model::time::QpcClock;
use bsp_model::units::{Bitrate, FrameRate};
use bsp_store::library::input::input_path;
use bsp_testkit::Watchdog;

use super::encode::Stream;
use super::frames::{Part, decode, decoder_on, open_decoder};
use super::pick::Pick;
use super::spool::SpoolReader;
use super::*;

/// An overlay with both parts on, sized for the fixture's small picture.
fn overlay() -> InputOverlay {
    let mut overlay = InputOverlay { on: true, ..InputOverlay::default() };
    overlay.mouse.on = true;
    overlay.mouse.style = MouseStyle::Preset(MousePreset::Plate);
    overlay.mouse.place = Place { x: 2_000, y: 5_000, height: 4_000 };
    overlay.keys.on = true;
    overlay.keys.style = KeysStyle::Preset(KeysPreset::Fill);
    overlay.keys.place = Place { x: 6_800, y: 5_000, height: 1_300 };
    // One cap at a custom place: Space two key units wider than its home.
    let space = CapCell { x: 15, y: 20, w: 33, h: 4 };
    overlay.keys.places = vec![CapPlace { key: CapKey::Key(KeyPos::SPACE), cell: space }];
    overlay
}

/// The fixture clip with one audio track per entry of `kinds` and a made-up input track.
fn pattern_clip(dir: &TempDir, kinds: &[AudioTrackKind]) -> PathBuf {
    let path = dir.join("clip.mp4");
    test_support::write_clip(&path, kinds, None);
    std::fs::write(input_path(&path), synthetic::file(9, 7)).unwrap();
    path
}

/// "Save with overlay" of `source` into `destination`.
fn overlay_job(source: &Path, destination: PathBuf) -> Job {
    Job {
        source: source.to_path_buf(),
        destination,
        range: None,
        video: Video::AsSource,
        sound: Sound::Copy { keep: Vec::new() },
        overlay: Some(overlay()),
        cover: None,
        adapter: None,
    }
}

/// The presented frames `wanted` of the clip at `path`, decoded by the GPU's own decoder on
/// the high-performance adapter, the one the tests' exports encode on, and filled in as the
/// export fills them (4:2:0 of a 4:4:4 frame).
fn decoded(path: &Path, wanted: &[usize]) -> Vec<Nv12> {
    let clip = Clip::open(path, None).unwrap();
    let mut decoder = open_decoder(None, &clip).unwrap_or_else(|_| panic!("the GPU decodes it"));
    decoder.prime().unwrap();
    let (width, height) = (clip.spec.width as usize, clip.spec.height as usize);
    let mut pictures: Vec<Option<Nv12>> = wanted.iter().map(|_| None).collect();
    let mut keep = |frame: &bsp_media::Frame| {
        let number = usize::try_from(frame.pts()).unwrap().checked_sub(clip.first);
        if let Some(slot) = number.and_then(|number| wanted.iter().position(|w| *w == number)) {
            let mut picture = Nv12::new(width, height, false);
            picture.fill(frame).unwrap();
            pictures[slot] = Some(picture);
        }
    };
    let last = clip.first + wanted.iter().max().copied().unwrap_or(0);
    let mut sample = Vec::new();
    for index in clip.key..=last.min(clip.last) {
        clip.file.read_sample(clip.video, index, &mut sample).unwrap();
        decoder.send(&mut sample, i64::try_from(index).unwrap()).unwrap();
        while let Some(decoded) = decoder.receive().unwrap() {
            keep(&decoded.into_host().unwrap());
        }
    }
    while let Some(decoded) = decoder.drain().unwrap() {
        keep(&decoded.into_host().unwrap());
    }
    pictures.into_iter().map(|picture| picture.expect("every wanted frame decodes")).collect()
}

/// The mean difference of the chroma of `a` and `b`, in code values.
fn chroma_difference(a: &Nv12, b: &Nv12) -> f64 {
    let sum: u64 = a.chroma().iter().zip(b.chroma()).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    #[expect(clippy::cast_precision_loss, reason = "sums over one small picture")]
    let mean = sum as f64 / a.chroma().len().max(1) as f64;
    mean
}

/// What the decoder's thread hands on for `part`, with room for every frame so it never waits.
fn handed_on(
    part: Part<'_>,
    pick: &Pick,
    decoder: &mut bsp_decode::Decoder,
    blank: &Nv12,
) -> Vec<(usize, Nv12)> {
    let room = pick.frames().max(1);
    let (filled, pictures) = mpsc::sync_channel(room);
    let (back, free) = mpsc::channel();
    for _ in 0..room {
        back.send(blank.clone()).unwrap();
    }
    let clocked = (&QpcClock as &dyn Clock, &Control::new());
    decode(part, pick, decoder, clocked, (&free, &filled)).unwrap();
    drop(filled);
    pictures.into_iter().collect()
}

/// The picture the pattern backend draws for sample `index` of `clip`, as the export fills it.
fn pattern_picture(clip: &Clip, index: usize) -> Nv12 {
    let (width, height) = (clip.spec.width as usize, clip.spec.height as usize);
    let pts = i64::try_from(index).unwrap();
    let drawn = decode_support::picture(width, height, 8, clip.is_full_chroma(), pts);
    let mut picture = Nv12::new(width, height, false);
    picture.fill(&drawn.into_frame().unwrap()).unwrap();
    picture
}

#[test]
fn the_decode_thread_hands_on_each_frame_the_pick_shows_from_the_keyframe_before_the_part() {
    let dir = TempDir::new("export-decode-thread");
    let source = pattern_clip(&dir, &[]);
    // Frames 35 to 64: five frames after the clip's second keyframe.
    let range = Some(Trim { start: frames(35), end: frames(64) });
    let clip = Clip::open(&source, range).unwrap();
    assert!(clip.key < clip.first, "the part starts after a keyframe: {}", clip.first);
    let blank = Nv12::new(clip.spec.width as usize, clip.spec.height as usize, false);
    // Half the rate: every second frame of the part.
    let (starts, end) = clip.starts();
    let rate = FrameRate::fps(test_support::FPS / 2);
    let pick = Pick::at_rate(&starts, end, clip.track.timescale(), rate);
    let shown: Vec<usize> = (0..clip.frames()).filter(|frame| pick.shows(*frame) > 0).collect();
    assert_eq!(shown.len(), 15);
    // A decoder that hands each frame out two sends late, as AMF and oneVPL may; the pattern
    // backend fails a send that breaks the contract (a sample before the header or the
    // keyframe, a gap).
    let mut decoder =
        decoder_on(&decode_support::delayed(2), &clip).unwrap_or_else(|_| panic!("opens"));
    // The second pass of a size's fit loop runs on the same decoder, flushed.
    for again in [false, true] {
        let part = Part { source: &source, range, again };
        let got = handed_on(part, &pick, &mut decoder, &blank);
        let numbers: Vec<usize> = got.iter().map(|(number, _)| *number).collect();
        assert_eq!(numbers, shown, "pass after another: {again}");
        for (number, picture) in &got {
            let wanted = pattern_picture(&clip, clip.first + number);
            assert!(picture.luma() == wanted.luma(), "frame {number}: its sample's luma");
            assert!(picture.chroma() == wanted.chroma(), "frame {number}: its sample's chroma");
        }
    }

    // A 4:4:4 clip, every frame: 4:2:0 pictures of its samples.
    let full = dir.join("full.mp4");
    test_support::write_full_chroma_clip(&full);
    let clip = Clip::open(&full, None).unwrap();
    let blank = Nv12::new(clip.spec.width as usize, clip.spec.height as usize, false);
    let pick = Pick::every(clip.frames());
    let mut decoder = decoder_on(&decode_support::pattern(), &clip).unwrap_or_else(|_| panic!());
    let part = Part { source: &full, range: None, again: false };
    let got = handed_on(part, &pick, &mut decoder, &blank);
    assert_eq!(got.len(), clip.frames());
    for (number, picture) in &got {
        let wanted = pattern_picture(&clip, clip.first + number);
        let same = picture.luma() == wanted.luma() && picture.chroma() == wanted.chroma();
        assert!(same, "frame {number}: its sample, in 4:2:0");
    }
}

#[test]
fn a_clip_the_graphics_card_does_not_decode_fails_with_the_decoders_refusal() {
    let dir = TempDir::new("export-decode-refused");
    let full = dir.join("full.mp4");
    test_support::write_full_chroma_clip(&full);
    let clip = Clip::open(&full, None).unwrap();
    let refusals = [
        DecodeError::Refused {
            codec: VideoCodec::Hevc,
            full_chroma: true,
            bit_depth: 8,
            why: Refusal::FullChroma,
        },
        DecodeError::NoBackend { vendor: 0x1414 },
        DecodeError::Runtime(RuntimeState::Missing),
    ];
    for refusal in refusals {
        let Err(failed) = decoder_on(&decode_support::refusing(refusal), &clip) else {
            panic!("{refusal}: the open is refused");
        };
        assert!(matches!(failed, ExportError::Decode(error) if error == refusal), "{failed}");
        assert_eq!(failed.cause(), Cause::Undecodable(refusal));
    }
    // The export decodes on the adapter it encodes on: one that is not there is no decoder.
    let Err(gone) = open_decoder(Some(u64::MAX), &clip) else { panic!("no such adapter") };
    assert_eq!(gone.cause(), Cause::Undecodable(DecodeError::NoAdapter), "{gone}");
}

/// A rectangle of a picture: left, top, right, bottom in pixels.
type Area = [usize; 4];

/// The mean difference of the luma of `a` and `b` inside `area` (or outside every one of
/// `areas` with `inside` false), in code values.
fn luma_difference(a: &Nv12, b: &Nv12, areas: &[Area], inside: bool) -> f64 {
    let width = a.width();
    let (mut sum, mut count) = (0u64, 0u64);
    for (at, (a, b)) in a.luma().iter().zip(b.luma()).enumerate() {
        let (x, y) = (at % width, at / width);
        let hit = areas.iter().any(|[l, t, r, b]| (*l..*r).contains(&x) && (*t..*b).contains(&y));
        if hit == inside {
            sum += u64::from(a.abs_diff(*b));
            count += 1;
        }
    }
    #[expect(clippy::cast_precision_loss, reason = "sums over one small picture")]
    let mean = sum as f64 / count.max(1) as f64;
    mean
}

/// The mean luma of `picture` inside `area`.
fn mean_luma(picture: &Nv12, [left, top, right, bottom]: Area) -> f64 {
    let rows = picture.luma().chunks_exact(picture.width()).skip(top).take(bottom - top);
    let values = rows.flat_map(|row| &row[left..right]);
    let (sum, count) =
        values.fold((0u64, 0u64), |(sum, count), v| (sum + u64::from(*v), count + 1));
    #[expect(clippy::cast_precision_loss, reason = "sums over one small picture")]
    let mean = sum as f64 / count.max(1) as f64;
    mean
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "pixels of a small test picture, clamped at 0"
)]
fn area([min, max]: [[f32; 2]; 2], inset: f32) -> Area {
    [min[0] + inset, min[1] + inset, max[0] - inset, max[1] - inset].map(|at| at.max(0.0) as usize)
}

/// Every sample of `track` as its bytes.
fn sample_bytes(file: &Mp4File, track: usize) -> Vec<Vec<u8>> {
    let count = file.samples(track).len();
    (0..count)
        .map(|index| {
            let mut bytes = Vec::new();
            file.read_sample(track, index, &mut bytes).unwrap();
            bytes
        })
        .collect()
}

/// When `track` starts presenting, from the file's presentation start, and for how long.
fn presented(track: &Track) -> (TimeSpan, TimeSpan) {
    let (start, _) = track.presented_range();
    (track.presentation_time(start), track.presented_duration())
}

fn files_in(dir: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The sound `packets` decode to, from the first packet's first sample.
fn decoded_sound<'a>(spec: &TrackSpec, packets: impl Iterator<Item = &'a [u8]>) -> Vec<f32> {
    let mut decoder = AudioDecoder::new(spec.as_audio().unwrap()).unwrap();
    let (mut sound, mut frame) = (Vec::new(), Vec::new());
    for packet in packets {
        decoder.decode(packet, &mut frame).unwrap();
        sound.extend_from_slice(&frame);
    }
    sound
}

/// How far `sound` is from `gain` times `wanted`, as a share of the wanted signal's level.
fn off_by(sound: &[f32], wanted: &[f32], gain: f32) -> f64 {
    let pairs = sound.iter().zip(wanted);
    let (error, level) = pairs.fold((0.0f64, 0.0f64), |(error, level), (sound, wanted)| {
        let wanted = f64::from(*wanted * gain);
        (error + (f64::from(*sound) - wanted).powi(2), level + wanted.powi(2))
    });
    (error / level.max(f64::MIN_POSITIVE)).sqrt()
}

/// The part of the fixture clip the sound tests take: frames 30 through 59, one second from
/// the clip's second keyframe.
fn second_part() -> Trim {
    Trim { start: frames(30), end: frames(59) }
}

#[test]
fn a_mixed_track_holds_each_kept_track_at_its_gain_from_the_parts_first_sample() {
    const CHANNELS: usize = 2;
    let dir = TempDir::new("export-mix");
    let source = pattern_clip(&dir, &[AudioTrackKind::Game, AudioTrackKind::Microphone]);
    let clip = Clip::open(&source, Some(second_part())).unwrap();
    // The clip's own sound from its first presented sample: both tracks hold the same sine.
    let first = clip.file.audio_tracks().next().unwrap();
    let track = clip.file.track(first).unwrap();
    let own = decoded_sound(&track.spec, sample_bytes(&clip.file, first).iter().map(Vec::as_slice));
    let hidden = usize::try_from(track.presented_range().0).unwrap();
    let part = &own[(hidden + 48_000) * CHANNELS..];
    let watch = (&QpcClock as &dyn Clock, &Control::new());
    let mut heard = Vec::new();
    let mut mix_of = |gains: &[u16]| {
        let rate = Bitrate::from_kbps(192);
        mix::mix(&clip, gains, rate, watch, &mut |done, total| heard.push((done, total))).unwrap()
    };

    // Two tracks, one at half its level: one and a half times the sine, one second of it.
    let mixed = mix_of(&[100, 50]).expect("two tracks to hear");
    assert_eq!(mixed.samples.len(), 48_000usize.div_ceil(AAC_FRAME as usize));
    assert_eq!(mixed.samples[0].pts, 0);
    let spec = mixed.spec.as_audio().unwrap();
    assert_eq!((spec.priming, spec.kind), (0, AudioTrackKind::Game), "nothing to hide");
    assert_eq!((spec.sample_rate(), spec.channels()), (48_000, 2));
    let packets = (0..mixed.samples.len()).map(|index| mixed.packet(index).unwrap());
    let sound = decoded_sound(&mixed.spec, packets);
    // Away from the two ends, where a decoder has no neighbour frame to overlap with.
    let middle = 2_048 * CHANNELS..46_000 * CHANNELS;
    let off = off_by(&sound[middle.clone()], &part[middle.clone()], 1.5);
    assert!(off < 0.05, "one and a half times the clip's sine, to the sample: off by {off}");
    // One sample late is a far worse match: the comparison sees a shift.
    let late = off_by(&sound[middle.clone()], &part[middle.start + CHANNELS..], 1.5);
    assert!(late > 2.0 * off && late > 0.1, "a shift of one sample shows: {late} against {off}");

    // A gain of 0 leaves a track out: the sine once, filed under the track that is heard.
    let alone = mix_of(&[0, 100]).expect("one track to hear");
    assert_eq!(alone.spec.as_audio().unwrap().kind, AudioTrackKind::Microphone);
    let packets = (0..alone.samples.len()).map(|index| alone.packet(index).unwrap());
    let sound = decoded_sound(&alone.spec, packets);
    let off = off_by(&sound[middle.clone()], &part[middle], 1.0);
    assert!(off < 0.05, "the one track at its own level: off by {off}");
    assert!(alone.bytes() > 0 && alone.packet(alone.samples.len()).is_none());
    // No track left: no sound track. A track past the gains' end is mixed as it is.
    assert!(mix_of(&[0, 0]).is_none());
    assert_eq!(mix::voices(&clip, &[0]).len(), 1);
    assert_eq!(heard.last(), Some(&(48_000, 48_000)), "the progress ends at the whole part");

    // Cancelled: the mix ends at its next block.
    let cancelled = Control::new();
    cancelled.cancel();
    let rate = Bitrate::from_kbps(128);
    let ended = mix::mix(&clip, &[], rate, (&QpcClock, &cancelled), &mut |_, _| {});
    assert!(matches!(ended, Err(ExportError::Cancelled)));
}

/// A pass's encoded video without an encoder: the fixture's own AV1 frames `taken`, as the
/// spool keeps them.
fn spooled(destination: &Path, taken: std::ops::Range<usize>) -> SpoolReader {
    let fixture = fixture();
    let mut spool = Spool::create(destination, VideoCodec::Av1, taken.len()).unwrap();
    for frame in taken {
        spool.push(&fixture.frames[frame], fixture.keyframes[frame]).unwrap();
    }
    spool.finish().unwrap()
}

#[test]
fn the_written_file_holds_the_part_to_the_frame_and_a_mixed_track_that_hides_nothing() {
    let dir = TempDir::new("export-write");
    let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone];
    let source = pattern_clip(&dir, &kinds);
    let destination = dir.join("part - Preset.mp4");
    let clip = Clip::open(&source, Some(second_part())).unwrap();
    let sound = Sound::Mix { bitrate: Bitrate::from_kbps(128), gains: vec![100, 100] };
    let target = Target::resolve(&Video::AsSource, &sound, &clip).unwrap();
    let control = Control::new();
    let mut heard = Vec::new();
    let mut told = |event| heard.push(event);
    let tracks = Tracks::read(&sound, &clip, (&QpcClock, &control), 30, &mut told).unwrap();
    let reader = spooled(&destination, 30..60);
    let video_bytes = reader.bytes();
    let encoded = Encoded { spec: fixture().video.clone(), reader };
    let progress = Progress { step: Step::Writing, pass: 1, frames_done: 0, frames: 30 };
    let file = NewFile { clip: &clip, target: &target, tracks: &tracks, progress };
    let summary = file.write(encoded, &destination, (&QpcClock, &control), &mut told).unwrap();
    let reading = Progress { step: Step::Reading, pass: 1, frames_done: 30, frames: 30 };
    assert_eq!(heard.last(), Some(&Event::Progress(reading)), "the mix told its end");
    assert_eq!(
        files_in(&dir),
        ["clip.bspinput", "clip.mp4", "part - Preset.mp4"],
        "the new file, no companion, no temp file"
    );

    let (before, after) = (Mp4File::open(&source).unwrap(), Mp4File::open(&destination).unwrap());
    assert_eq!(after.tracks().len(), 2, "the video and one sound track");
    // The video: the part's thirty frames, each at its time, one second to the frame.
    let video = after.track(after.video_track().unwrap()).unwrap();
    let ticks = fixture().frame_ticks();
    let times: Vec<i64> = video.samples.iter().map(|sample| sample.pts).collect();
    assert_eq!(times, (0..30).map(|frame| frame * ticks).collect::<Vec<_>>());
    assert_eq!((after.duration(), summary.duration), (frames(30), frames(30)));
    assert_eq!(presented(video), (TimeSpan::ZERO, frames(30)));
    let own = sample_bytes(&before, before.video_track().unwrap());
    assert_eq!(sample_bytes(&after, after.video_track().unwrap()), own[30..60]);

    // The sound: one track, from its first sample, with no edit that hides or delays anything.
    let [audio] = after.audio_tracks().collect::<Vec<_>>()[..] else { panic!("one sound track") };
    let mixed = after.track(audio).unwrap();
    let spec = mixed.spec.as_audio().unwrap();
    assert_eq!((spec.sample_rate(), spec.channels(), spec.kind), (48_000, 2, kinds[0]));
    assert_eq!((mixed.edit.media_time, mixed.edit.empty), (0, 0), "an edit that hides nothing");
    assert_eq!(mixed.samples.len(), 48_000usize.div_ceil(AAC_FRAME as usize));
    assert_eq!(presented(mixed), (TimeSpan::ZERO, TimeSpan::from_secs(1)));

    // The size the fit loop reckons with before the file is written holds for the file.
    let counts = [30, mixed.samples.len()];
    let reckoned = video_bytes + tracks.bytes() + fit::container_bound(&counts, 2);
    let bytes = summary.bytes.as_bytes();
    assert_eq!(bytes, std::fs::metadata(&destination).unwrap().len());
    assert!(bytes <= reckoned && reckoned < bytes + 16_384, "{bytes} of {reckoned}");
}

#[test]
fn a_cut_writes_frames_of_one_length_and_a_cancel_leaves_no_file() {
    let dir = TempDir::new("export-write-cut");
    let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone];
    let source = pattern_clip(&dir, &kinds);
    let destination = dir.join("cut.mp4");
    let clip = Clip::open(&source, None).unwrap();
    let sound = Sound::Copy { keep: vec![false, true] };
    // Half the clip's rate: 45 frames of the 90, each two of the clip's frames long.
    let rate = FrameRate::fps(test_support::FPS / 2);
    let (starts, end) = clip.starts();
    let whole = Target::resolve(&Video::AsSource, &sound, &clip).unwrap();
    let target = Target {
        plan: Plan { frame_rate: rate, ..whole.plan },
        pick: Pick::at_rate(&starts, end, clip.track.timescale(), rate),
        paced: true,
        ..whole
    };
    assert_eq!(target.pick.frames(), 45);
    let control = Control::new();
    let tracks = Tracks::read(&sound, &clip, (&QpcClock, &control), 45, &mut |_| {}).unwrap();
    let TrackSpec::Video(video) = fixture().video.clone() else { panic!("the fixture's video") };
    let spec = TrackSpec::Video(VideoSpec { frame_rate: rate, ..video });
    let progress = Progress { step: Step::Writing, pass: 1, frames_done: 0, frames: 45 };
    let file = NewFile { clip: &clip, target: &target, tracks: &tracks, progress };

    // Cancelled while it writes: nothing stays, not the part file either.
    let cancelled = Control::new();
    cancelled.cancel();
    let encoded = Encoded { spec: spec.clone(), reader: spooled(&destination, 0..45) };
    assert!(file.write(encoded, &destination, (&QpcClock, &cancelled), &mut |_| {}).is_err());
    assert_eq!(files_in(&dir), ["clip.bspinput", "clip.mp4"]);

    let encoded = Encoded { spec, reader: spooled(&destination, 0..45) };
    let summary = file.write(encoded, &destination, (&QpcClock, &control), &mut |_| {}).unwrap();
    let after = Mp4File::open(&destination).unwrap();
    let video = after.track(after.video_track().unwrap()).unwrap();
    let ticks = 2 * fixture().frame_ticks();
    let times: Vec<(i64, i64)> =
        video.samples.iter().map(|sample| (sample.pts, i64::from(sample.duration))).collect();
    assert_eq!(times, (0..45).map(|frame| (frame * ticks, ticks)).collect::<Vec<_>>());
    assert_eq!(video.spec.as_video().unwrap().frame_rate, rate);
    assert_eq!((after.duration(), summary.duration), (frames(90), frames(90)));
    // The copied sound: the kept track alone, its bytes the clip's.
    let before = Mp4File::open(&source).unwrap();
    let [kept] = after.audio_tracks().collect::<Vec<_>>()[..] else { panic!("one kept track") };
    assert_eq!(after.track(kept).unwrap().spec.as_audio().unwrap().kind, kinds[1]);
    let own = before.audio_tracks().nth(1).unwrap();
    assert_eq!(sample_bytes(&after, kept), sample_bytes(&before, own));
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter and its hardware encoder"]
fn an_exported_clip_holds_the_overlay_at_its_places_and_the_clips_own_sound() {
    let _watchdog = Watchdog::new("export end to end", Duration::from_mins(2));
    let dir = TempDir::new("export-e2e");
    let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone];
    let source = pattern_clip(&dir, &kinds);
    let destination = dir.join("clip (overlay).mp4");
    let job = overlay_job(&source, destination.clone());
    let overlay = job.overlay.clone().unwrap();
    let mut heard = Vec::new();
    let report = run(&job, &QpcClock, &Control::new(), &mut |event| heard.push(event))
        .expect("the export runs");
    eprintln!("export: {report:?}");
    assert_eq!((report.frames, report.passes), (test_support::FRAMES as u64, 1));
    assert_eq!(heard.first(), Some(&Event::Started { plan: report.plan, frames: report.frames }));
    let encoded = Progress {
        step: Step::Encoding,
        pass: 1,
        frames_done: report.frames,
        frames: report.frames,
    };
    assert!(heard.contains(&Event::Progress(encoded)), "the pass told its end: {heard:?}");
    assert!(matches!(heard.last(), Some(Event::Progress(Progress { step: Step::Writing, .. }))));
    assert_eq!(
        files_in(&dir),
        ["clip (overlay).mp4", "clip.bspinput", "clip.mp4"],
        "the new file, no companion, no temp file"
    );

    // The video: the clip's shape, every frame at its time.
    let (before, after) = (Mp4File::open(&source).unwrap(), Mp4File::open(&destination).unwrap());
    let video = |file: &Mp4File| file.track(file.video_track().unwrap()).unwrap().clone();
    let (source_video, video) = (video(&before), video(&after));
    let (old, new) = (source_video.spec.as_video().unwrap(), video.spec.as_video().unwrap());
    assert_eq!(
        (new.config.codec(), new.width, new.height, new.frame_rate, new.timescale),
        (old.config.codec(), old.width, old.height, old.frame_rate, old.timescale)
    );
    assert_eq!(after.duration(), before.duration());
    assert_eq!(presented(&video), presented(&source_video));
    let times =
        |track: &Track| track.samples.iter().map(|s| (s.pts, s.duration)).collect::<Vec<_>>();
    assert_eq!(times(&video), times(&source_video), "every frame at its tick");

    // The picture, at three frames: W is held at the first and the third and up at the second
    // (`bsp_input::synthetic`: down for 700 of every 1300 ms; the track leads the video by 5 s).
    let wanted = [12, 36, 54];
    let (clean, exported) = (decoded(&source, &wanted), decoded(&destination, &wanted));
    let input = Input::open(&source, (TimeSpan::ZERO, before.duration())).unwrap();
    let frame = [old.width, old.height];
    let mut painter = Painter::new(&overlay, &input.overview, frame).unwrap();
    let (pad, keys) = painter.areas();
    let (pad, keys) = (pad.expect("the pad is on the frame"), keys.expect("the keyboard too"));
    let track = synthetic::track(9, 7);
    // The caps stand at their places, as the editor draws them.
    painter.paint(&track, input.track_ms(frames(0)), &mut clean[0].clone());
    assert_places(&painter);
    let mut w_luma = Vec::new();
    for ((number, clean), exported) in wanted.iter().zip(clean).zip(&exported) {
        let at = frames(i64::try_from(*number).unwrap());
        let at_ms = input.track_ms(at);
        let mut expected = clean.clone();
        painter.paint(&track, at_ms, &mut expected);
        let w = area(painter.cap_box(CapKey::Key(KeyPos::W)).expect("the W cap"), 2.0);
        let parts = [pad, keys];
        let drawn = luma_difference(&expected, &clean, &[pad], true);
        let in_pad = luma_difference(exported, &expected, &[pad], true);
        let in_keys = luma_difference(exported, &expected, &[keys], true);
        let keys_drawn = luma_difference(&expected, &clean, &[keys], true);
        let outside = luma_difference(exported, &clean, &parts, false);
        eprintln!(
            "frame {number} at {at_ms} ms: pad drawn {drawn:.1}, exported off by {in_pad:.2}; \
             keys drawn {keys_drawn:.1}, exported off by {in_keys:.2}; outside off by \
             {outside:.2}; W {:.1}",
            mean_luma(exported, w)
        );
        assert!(drawn > 4.0 && keys_drawn > 4.0, "frame {number}: the parts change the picture");
        // The encoder's loss at the clip's own bitrate, ours: a part must be far nearer to its
        // painted picture than to the clip without it.
        assert!(in_pad < drawn / 3.0, "frame {number}: the pad at its place: {in_pad} of {drawn}");
        assert!(
            in_keys < keys_drawn / 3.0,
            "frame {number}: the caps at their places: {in_keys} of {keys_drawn}"
        );
        assert!(outside < in_pad.max(in_keys).max(2.0) * 2.0, "frame {number}: the clip's picture");
        w_luma.push(mean_luma(exported, w));
    }
    // The Fill look: a held cap is white inside, an idle one dark.
    assert!(w_luma[0] > w_luma[1] + 60.0 && w_luma[2] > w_luma[1] + 60.0, "W held: {w_luma:?}");

    assert_eq!(after.audio_tracks().count(), kinds.len());
    assert_sound(&before, &after, &video);
}

/// The caps at their places as the editor draws them: W three quarters of a key right of A,
/// the board's row stagger, S a whole key; and Space at a custom width in the overlay's
/// places, its right edge 37 quarters (9.25 keys) right of A's, where its home ends 29 right.
fn assert_places(painter: &Painter) {
    let cap = |key: KeyPos| painter.cap_box(CapKey::Key(key)).expect("the cap");
    let (a, s, w) = (cap(KeyPos::A)[0], cap(KeyPos::S)[0], cap(KeyPos::W)[0]);
    let stagger = (w[0] - a[0]) / (s[0] - a[0]);
    assert!((stagger - 0.75).abs() < 0.01 && w[1] < a[1], "W over A and S: {stagger}");
    let reach = (cap(KeyPos::SPACE)[1][0] - cap(KeyPos::A)[1][0]) / (s[0] - a[0]);
    assert!((reach - 9.25).abs() < 0.01, "the own wide Space: {reach}");
}

/// The sound of the export `after` of the clip `before`: every track's samples as the clip has
/// them, at the clip's times; `video` is the export's video track.
fn assert_sound(before: &Mp4File, after: &Mp4File, video: &Track) {
    let tracks = |file: &Mp4File| file.audio_tracks().collect::<Vec<_>>();
    for (old, new) in tracks(before).into_iter().zip(tracks(after)) {
        assert_eq!(sample_bytes(after, new), sample_bytes(before, old), "the samples' bytes");
        let (old, new) = (before.track(old).unwrap(), after.track(new).unwrap());
        assert_eq!(new.spec.as_audio().map(|a| &a.asc), old.spec.as_audio().map(|a| &a.asc));
        assert_eq!(presented(new), presented(old), "what the track presents and when");
        // The engine's end-to-end check: the sound starts within one AAC frame of the video.
        let offset = presented(new).0 - presented(video).0;
        let aac_frame = new.spec.span(i64::from(AAC_FRAME));
        assert!(offset <= aac_frame, "audio offset {offset}");
    }
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter and its hardware encoder"]
fn a_cancelled_export_and_one_with_nothing_to_draw_leave_no_file() {
    let _watchdog = Watchdog::new("export cancel", Duration::from_mins(2));
    let dir = TempDir::new("export-cancel");
    let source = pattern_clip(&dir, &[AudioTrackKind::Game]);
    let job = overlay_job(&source, dir.join("out.mp4"));
    let kept = ["clip.bspinput", "clip.mp4"];
    // Cancelled before its first frame, with the encoder open and the spool made.
    let control = Control::new();
    control.cancel();
    let cancelled = run(&job, &QpcClock, &control, &mut |_| {});
    assert!(matches!(cancelled, Err(ExportError::Cancelled)), "{cancelled:?}");
    assert_eq!(files_in(&dir), kept);
    // Cancelled while the file is written: the word comes with the writing's first progress.
    let control = Control::new();
    let late = run(&job, &QpcClock, &control, &mut |event| {
        if matches!(event, Event::Progress(Progress { step: Step::Writing, .. })) {
            control.cancel();
        }
    });
    assert!(matches!(late, Err(ExportError::Cancelled)), "{late:?}");
    assert_eq!(files_in(&dir), kept);
    // Paused between two frames and resumed from another thread: the session waits and the
    // export ends with every frame. (That a paused export waits is `control`'s own test.)
    let control = &Control::new();
    let (paused, heard) = mpsc::channel();
    let mut asked = false;
    let resumed = std::thread::scope(|scope| {
        scope.spawn(move || heard.recv().is_ok().then(|| control.resume()));
        let report = run(&job, &QpcClock, control, &mut |event| {
            let encoding = matches!(event, Event::Progress(Progress { step: Step::Encoding, .. }));
            if encoding && !std::mem::replace(&mut asked, true) {
                control.pause();
                paused.send(()).unwrap();
            }
        });
        drop(paused);
        report
    });
    assert_eq!(resumed.expect("a resumed export ends").frames, test_support::FRAMES as u64);
    std::fs::remove_file(&job.destination).unwrap();
    // The layer switched off: refused before anything is opened. A preset exports such a clip
    // without the overlay instead, which `every_shipped_preset_exports...` runs.
    let off = Job { overlay: Some(InputOverlay::default()), ..job.clone() };
    let refused = run(&off, &QpcClock, &Control::new(), &mut |_| {});
    assert!(matches!(refused, Err(ExportError::NothingToDraw)), "{refused:?}");
    // A clip without its companion.
    std::fs::remove_file(input_path(&job.source)).unwrap();
    let bare = run(&job, &QpcClock, &Control::new(), &mut |_| {});
    assert!(matches!(bare, Err(ExportError::NoInput)), "{bare:?}");
    assert_eq!(files_in(&dir), ["clip.mp4"]);
}

/// A moving pattern with fine detail, so the decoder and the encoder have work: a tile of
/// noise over a gradient, shifted by `frame` pixels.
fn pattern(picture: &mut Nv12, tile: &[u8], frame: usize) {
    let (width, height) = (picture.width(), picture.height());
    picture.write_luma(|x, y| {
        let noise = tile[((y + frame) % 256) * 256 + (x + frame * 3) % 256];
        let ramp = u8::try_from(x * 160 / width + y * 40 / height).unwrap();
        16 + ramp / 2 + noise / 4
    });
}

/// The pattern clip of the GPU tests: its stream, its length and how many sound tracks it has.
#[derive(Clone, Copy)]
struct PatternClip {
    stream: Stream,
    seconds: u32,
    /// Sound tracks, each the fixture's sine over the clip's length.
    sound: usize,
}

/// The bytes of a pattern clip: the video from the spool, the fixture's sine frames in turn.
struct PatternSamples<'a>(&'a mut SpoolReader);

impl SampleSource for PatternSamples<'_> {
    fn bytes(&mut self, track: usize, sample: usize) -> bsp_media::Result<&[u8]> {
        if track == 0 {
            return self.0.read(sample).map_err(|_| MediaError::InvalidInput("the spool"));
        }
        let aac = &fixture().aac;
        Ok(&aac[sample % aac.len()])
    }
}

/// Writes the pattern clip `clip` at `path`, with a made-up input track.
fn write_pattern_clip(path: &Path, clip: PatternClip) {
    let PatternClip { stream, seconds, sound } = clip;
    let (width, height) = (stream.width as usize, stream.height as usize);
    let mut stage = Stage::open(stream, None).unwrap();
    let header = stage.sequence_header().unwrap();
    let spec = TrackSpec::Video(
        VideoSpec::from_encoder(stream.codec, &header, stream.frame_rate).unwrap(),
    );
    let frames = (stream.frame_rate.rounded() * seconds) as usize;
    let mut spool = Spool::create(path, stream.codec, frames).unwrap();
    let mut noise = 0x9E37_79B9_7F4A_7C15_u64;
    let tile: Vec<u8> = (0..256 * 256)
        .map(|_| {
            noise ^= noise << 13;
            noise ^= noise >> 7;
            noise ^= noise << 17;
            (noise >> 56) as u8
        })
        .collect();
    let mut picture = Nv12::new(width, height, false);
    for frame in 0..frames {
        pattern(&mut picture, &tile, frame);
        stage.encode(&picture, &mut spool, &QpcClock).unwrap();
    }
    stage.finish(&mut spool).unwrap();
    let mut reader = spool.finish().unwrap();
    let ticks = i64::from(spec.as_video().unwrap().frame_duration());
    let samples: Vec<SampleMeta> = reader
        .samples()
        .iter()
        .zip(0i64..)
        .map(|(sample, frame)| SampleMeta {
            size: sample.size,
            pts: frame * ticks,
            duration: u32::try_from(ticks).unwrap(),
            keyframe: sample.keyframe,
        })
        .collect();
    // The fixture's sine frames again and again, stamped as the fixture stamps them.
    let fixture = fixture();
    let priming = i64::from(test_support::PRIMING);
    let packets = (seconds as usize * 48_000).div_ceil(AAC_FRAME as usize) + 1;
    let sine: Vec<SampleMeta> = (0..packets)
        .zip(0i64..)
        .map(|(packet, index)| SampleMeta {
            size: u32::try_from(fixture.aac[packet % fixture.aac.len()].len()).unwrap(),
            pts: index * i64::from(AAC_FRAME) - priming,
            duration: AAC_FRAME,
            keyframe: true,
        })
        .collect();
    let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone, AudioTrackKind::System];
    let specs: Vec<TrackSpec> =
        kinds.iter().take(sound).map(|kind| fixture.audio_track(*kind)).collect();
    let mut tracks = vec![SourcedTrack { spec: &spec, samples: &samples }];
    tracks.extend(specs.iter().map(|spec| SourcedTrack { spec, samples: &sine }));
    let clip = SourcedClip { tracks: &tracks, window: None, created: None };
    clip.write(path, &mut PatternSamples(&mut reader)).unwrap();
    std::fs::write(input_path(path), synthetic::file_with_depth(seconds + 6, 7)).unwrap();
}

/// A 1440p pattern clip of `codec` at `fps` and `mbps` Mbit/s with two sound tracks.
fn pattern_1440p(codec: VideoCodec, fps: u32, seconds: u32, mbps: u32) -> PatternClip {
    let stream = Stream {
        codec,
        width: 2560,
        height: 1440,
        frame_rate: FrameRate::fps(fps),
        rate: RateControl::Bitrate(Bitrate::from_mbps(mbps)),
    };
    PatternClip { stream, seconds, sound: 2 }
}

/// The job that exports `source` with the values of `preset` in `codec`, as the app's queue
/// asks for it.
fn preset_job(
    source: &Path,
    destination: PathBuf,
    preset: &ExportPreset,
    codec: VideoCodec,
) -> Job {
    let mut overlay = InputOverlay { on: true, ..InputOverlay::default() };
    (overlay.mouse.on, overlay.keys.on) = (true, true);
    Job {
        source: source.to_path_buf(),
        destination,
        range: None,
        video: Video::Preset {
            codec,
            limit: preset.limit,
            picture: preset.picture,
            frame_rate: preset.frame_rate,
        },
        sound: Sound::Mix { bitrate: preset.sound_bitrate, gains: Vec::new() },
        overlay: preset.overlay.then_some(overlay),
        cover: None,
        adapter: None,
    }
}

/// What a finished preset export must be, read back from its file.
fn assert_exported(job: &Job, report: &Report, codec: VideoCodec, source_first: &Nv12) {
    let file = Mp4File::open(&job.destination).unwrap();
    let video = file.track(file.video_track().unwrap()).unwrap();
    let spec = video.spec.as_video().unwrap();
    let plan = report.plan;
    assert_eq!(spec.config.codec(), codec);
    assert_eq!((spec.width, spec.height), (plan.size.width, plan.size.height));
    assert_eq!(spec.frame_rate, plan.frame_rate);
    assert_eq!(video.samples.len() as u64, report.frames);
    assert_eq!(file.duration(), report.duration);
    assert_eq!(report.bytes.as_bytes(), std::fs::metadata(&job.destination).unwrap().len());
    let [audio] = file.audio_tracks().collect::<Vec<_>>()[..] else { panic!("one sound track") };
    let mixed = file.track(audio).unwrap();
    assert_eq!((mixed.edit.media_time, mixed.edit.empty), (0, 0), "an edit that hides nothing");
    let length = presented(mixed).1;
    assert!((length - report.duration).abs() < TimeSpan::from_millis(40), "sound of {length}");
    // The first frame is the clip's, at the new size.
    let exported = decoded(&job.destination, &[0]);
    let mut wanted = Nv12::new(spec.width as usize, spec.height as usize, false);
    let from = [source_first.width(), source_first.height()];
    let to = [wanted.width(), wanted.height()];
    if from == to {
        wanted = source_first.clone();
    } else {
        Scaler::new(from, to).scale(source_first, &mut wanted).unwrap();
    }
    // Away from the overlay's parts, which the export paints and the clip's own frame lacks:
    // the top fifth of the picture.
    let top = [0, 0, to[0], to[1] / 5];
    let off = luma_difference(&exported[0], &wanted, &[top], true);
    eprintln!("    first frame off by {off:.2} code values in its top fifth");
    assert!(off < 12.0, "the clip's picture, scaled: off by {off}");
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter, its hardware encoder and decoder;             release mode, `cargo test --release`: the debug build reads back and fills 1440p             frames unoptimised and runs past the watchdog"]
fn every_shipped_preset_exports_in_every_codec_the_card_offers() {
    let _watchdog = Watchdog::new("export presets", Duration::from_mins(10));
    let dir = TempDir::new("export-presets");
    let source = dir.join("pattern.mp4");
    write_pattern_clip(&source, pattern_1440p(VideoCodec::Av1, 120, 2, 50));
    let source_first = decoded(&source, &[0]).remove(0);
    // The shipped three and a size that makes the ladder and the fit loop work on two seconds.
    let mut presets = ExportPreset::shipped().to_vec();
    let small = Limit::megabytes(1);
    presets.push(ExportPreset { name: "Small".to_owned(), limit: small, ..presets[0].clone() });
    let mut made = 0;
    for codec in [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1] {
        for preset in &presets {
            let name = format!("pattern - {} {}.mp4", preset.name, codec.label());
            let job = preset_job(&source, dir.join(&name), preset, codec);
            let mut heard = Vec::new();
            let exported = run(&job, &QpcClock, &Control::new(), &mut |event| heard.push(event));
            let report = match exported {
                Ok(report) => report,
                Err(ExportError::NoCodec(_)) => {
                    eprintln!("{}: this graphics card does not encode it", codec.label());
                    break;
                }
                Err(error) => panic!("{name}: {error}"),
            };
            let Plan { size, frame_rate, video_bitrate, .. } = report.plan;
            eprintln!(
                "{name}: {size} at {} fps and {video_bitrate}, {} frames, {} in {} pass(es)",
                frame_rate.rounded(),
                report.frames,
                report.bytes,
                report.passes
            );
            assert_eq!(
                heard.first(),
                Some(&Event::Started { plan: report.plan, frames: report.frames })
            );
            let steps = |step| {
                heard.iter().any(|event| matches!(event, Event::Progress(p) if p.step == step))
            };
            assert!(steps(Step::Reading) && steps(Step::Encoding) && steps(Step::Writing));
            // 120 fps cut to the preset's 60, or to what its size leaves, over two seconds.
            assert!(frame_rate.rounded() <= 60, "{frame_rate:?}");
            assert_eq!(report.frames, u64::from(2 * frame_rate.rounded()));
            assert_eq!(report.duration, TimeSpan::from_secs(2));
            if let Limit::Size(limit) = preset.limit {
                assert!(report.bytes <= limit, "{} for a limit of {limit}", report.bytes);
            }
            assert_exported(&job, &report, codec, &source_first);
            made += 1;
        }
    }
    assert!(made >= presets.len(), "at least one codec exports: {made}");
    // A clip whose overlay shows nothing is exported without it, not refused.
    std::fs::remove_file(input_path(&source)).unwrap();
    let job = preset_job(&source, dir.join("bare.mp4"), &presets[2], VideoCodec::H264);
    let bare = run(&job, &QpcClock, &Control::new(), &mut |_| {}).expect("without its overlay");
    assert_eq!((bare.rasters, bare.frames), (0, 120));
    assert_eq!(bare.plan.size.height, 1080, "Compact: the smaller picture");
}

/// A re-encode in place: every sound track copied as bytes, the picture and the frame
/// rate cut to the template's, at constant quality or at a bitrate, every frame's time kept
/// where the rate stays; a 4:4:4 clip is refused, since the result is a library clip.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter, its hardware encoder and decoder; \
            release mode, `cargo test --release`: the debug build reads back 1440p frames \
            unoptimised"]
fn a_re_encode_keeps_every_sound_track_and_cuts_the_picture_to_the_template() {
    let _watchdog = Watchdog::new("re-encode", Duration::from_mins(10));
    let dir = TempDir::new("export-recode");
    let source = dir.join("pattern.mp4");
    write_pattern_clip(&source, pattern_1440p(VideoCodec::Av1, 120, 2, 50));
    let before = Mp4File::open(&source).unwrap();
    let rates = [RateControl::Quality(30), RateControl::Bitrate(Bitrate::from_mbps(8))];
    let mut made = 0;
    for codec in [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1] {
        for (rate, fps) in rates.into_iter().zip([None, Some(60)]) {
            let name = format!("recode {} {rate:?}.mp4", codec.label());
            let job = Job {
                source: source.clone(),
                destination: dir.join(&name),
                range: None,
                video: Video::Recode { codec, rate, lines: Some(1080), fps },
                sound: Sound::Copy { keep: Vec::new() },
                overlay: None,
                cover: None,
                adapter: None,
            };
            let report = match run(&job, &QpcClock, &Control::new(), &mut |_| {}) {
                Ok(report) => report,
                Err(ExportError::NoCodec(_)) => {
                    eprintln!("{}: this graphics card does not encode it", codec.label());
                    break;
                }
                Err(error) => panic!("{name}: {error}"),
            };
            eprintln!("{name}: {} frames, {}", report.frames, report.bytes);
            let after = Mp4File::open(&job.destination).unwrap();
            let video = after.track(after.video_track().unwrap()).unwrap();
            let spec = video.spec.as_video().unwrap();
            assert_eq!(spec.config.codec(), codec);
            assert_eq!((spec.width, spec.height), (1920, 1080), "{name}: the template's picture");
            let rate = fps.unwrap_or(120);
            assert_eq!(spec.frame_rate.rounded(), rate, "{name}");
            assert_eq!(report.frames, u64::from(2 * rate), "{name}: every frame of the rate");
            assert_eq!(report.duration, TimeSpan::from_secs(2), "{name}: the clip's length");
            assert_sound(&before, &after, video);
            made += 1;
        }
    }
    assert!(made > 0, "at least one codec re-encodes");
    let full = dir.join("full.mp4");
    test_support::write_full_chroma_clip(&full);
    let job = Job {
        source: full,
        destination: dir.join("full recode.mp4"),
        range: None,
        video: Video::Recode {
            codec: VideoCodec::H264,
            rate: RateControl::Quality(30),
            lines: None,
            fps: None,
        },
        sound: Sound::Copy { keep: Vec::new() },
        overlay: None,
        cover: None,
        adapter: None,
    };
    let refused = run(&job, &QpcClock, &Control::new(), &mut |_| {});
    assert!(matches!(refused, Err(ExportError::FullChroma)), "{refused:?}");
}

/// The pixel format and the codec of the video of `path` as `ffprobe` reads them: "yuv420p,h264".
fn probed(path: &Path) -> String {
    let mut command = Command::new("ffprobe");
    command.args(["-v", "error", "-select_streams", "v:0", "-show_entries"]);
    command.args(["stream=pix_fmt,codec_name", "-of", "csv=p=0"]).arg(path);
    #[expect(clippy::disallowed_methods, reason = "the test thread waits for its own ffprobe")]
    let output = command.output().expect("ffprobe on PATH");
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let mut fields: Vec<&str> = text.split(',').collect();
    fields.sort_unstable();
    fields.join(",")
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter, its hardware encoder and decoder"]
fn a_full_chroma_clip_exports_with_a_preset_as_420() {
    let _watchdog = Watchdog::new("export 4:4:4", Duration::from_mins(3));
    let dir = TempDir::new("export-full-chroma");
    let source = dir.join("full.mp4");
    test_support::write_full_chroma_clip(&source);
    // The clip's first frame as the GPU decodes it, made 4:2:0 by the export's own rule.
    let source_first = decoded(&source, &[0]).remove(0);
    let preset = &ExportPreset::shipped()[0];
    let mut made = 0;
    for codec in [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1] {
        let name = format!("full - {} {}.mp4", preset.name, codec.label());
        let job = preset_job(&source, dir.join(&name), preset, codec);
        let report = match run(&job, &QpcClock, &Control::new(), &mut |_| {}) {
            Ok(report) => report,
            Err(ExportError::NoCodec(_)) => {
                eprintln!("{}: this graphics card does not encode it", codec.label());
                continue;
            }
            Err(error) => panic!("{name}: {error}"),
        };
        assert_eq!(report.frames, 36, "every frame of the clip");
        let label = match codec {
            VideoCodec::H264 => "h264",
            VideoCodec::Hevc => "hevc",
            VideoCodec::Av1 => "av1",
        };
        let probe = probed(&job.destination);
        eprintln!("{name}: ffprobe reads {probe}");
        assert_eq!(probe, format!("{label},yuv420p"), "{name}: 4:2:0 in the file");
        assert_exported(&job, &report, codec, &source_first);
        let exported = decoded(&job.destination, &[0]).remove(0);
        let off = chroma_difference(&exported, &source_first);
        eprintln!("    first frame's chroma off by {off:.2} code values");
        assert!(off < 4.0, "{name}: the clip's colours, each block's mean: off by {off}");
        made += 1;
    }
    assert!(made > 0, "at least one codec exports");
    // "Save with overlay" of a 4:4:4 clip stays refused: its result would lose the chroma.
    let refused =
        run(&overlay_job(&source, dir.join("o.mp4")), &QpcClock, &Control::new(), &mut |_| {});
    assert!(matches!(refused, Err(ExportError::FullChroma)), "{refused:?}");
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter, its hardware encoder and decoder"]
fn an_exported_part_holds_its_frames_to_the_frame() {
    let _watchdog = Watchdog::new("export part", Duration::from_mins(2));
    let dir = TempDir::new("export-part");
    let source = pattern_clip(&dir, &[AudioTrackKind::Game]);
    let destination = dir.join("part.mp4");
    // Frames 30 to 59 at the clip's own codec and size, without an overlay.
    let job = Job {
        range: Some(second_part()),
        overlay: None,
        cover: None,
        ..overlay_job(&source, destination.clone())
    };
    let report = run(&job, &QpcClock, &Control::new(), &mut |_| {}).expect("the export runs");
    assert_eq!(report.frames, 30);
    let all: Vec<usize> = (0..test_support::FRAMES).collect();
    let clip = decoded(&source, &all);
    let part = decoded(&destination, &(0..30).collect::<Vec<_>>());
    for (number, exported) in part.iter().enumerate() {
        let at = 30 + number;
        let off = |frame: usize| luma_difference(exported, &clip[frame], &[], false);
        let (own, before, after) = (off(at), off(at - 1), off(at + 1));
        assert!(
            own < before && own < after,
            "frame {number} of the part is the clip's {at}: off by {own:.2}, its neighbours \
             {before:.2} and {after:.2}"
        );
    }
}

/// The export's speed (module doc). `BSP_EXPORT_BENCH=<codec>:<fps>:<seconds>:<rounds>:<mbps>`
/// picks the 1440p pattern clip and how often it is exported; `av1:144:10:1:50` by default.
/// `BSP_EXPORT_SOURCE=<file>` exports a pattern clip an earlier run kept instead of making one,
/// so the process's memory is the export's alone.
/// `BSP_EXPORT_PRESETS` names what is exported, separated by commas: `overlay` ("Save with
/// overlay", the default), `discord`, `youtube`, `compact` (the shipped presets by their id).
/// `BSP_EXPORT_KEEP=<folder>` keeps a copy of the pattern clip, its input track and every
/// exported file there.
#[test]
#[ignore = "bench: GPU and its hardware encoder, release mode on request, `cargo test --release \
            -p bsp-engine --lib -- --ignored export_speed --nocapture`"]
fn export_speed_against_real_time() {
    let _watchdog = Watchdog::new("export speed", Duration::from_mins(60));
    let asked = std::env::var("BSP_EXPORT_BENCH").unwrap_or_else(|_| "av1:144:10:1:50".to_owned());
    let mut parts = asked.split(':');
    let codec = match parts.next() {
        Some("hevc") => VideoCodec::Hevc,
        Some("h264") => VideoCodec::H264,
        _ => VideoCodec::Av1,
    };
    let mut number = |default: u32| parts.next().and_then(|n| n.parse().ok()).unwrap_or(default);
    let (fps, seconds, rounds, mbps) = (number(144), number(10), number(1), number(50));
    let presets = std::env::var("BSP_EXPORT_PRESETS").unwrap_or_else(|_| "overlay".to_owned());
    let keep = std::env::var_os("BSP_EXPORT_KEEP").map(PathBuf::from);
    let dir = TempDir::new("export-speed");
    let kept = std::env::var_os("BSP_EXPORT_SOURCE").map(PathBuf::from);
    let source = kept.clone().unwrap_or_else(|| dir.join("pattern.mp4"));
    if kept.is_none() {
        write_pattern_clip(&source, pattern_1440p(codec, fps, seconds, mbps));
    }
    let size = std::fs::metadata(&source).unwrap().len();
    let decoded = {
        let clip = Clip::open(&source, None).unwrap();
        eprintln!(
            "pattern clip: {:?} {} at {} fps, {:.1} s, {size} bytes",
            clip.spec.config.codec(),
            clip.size(),
            clip.spec.frame_rate.rounded(),
            clip.length().as_secs_f64()
        );
        u32::try_from(clip.last - clip.key + 1).unwrap()
    };
    if let (Some(keep), None) = (&keep, &kept) {
        // For a run of the worker process on the same clip.
        std::fs::copy(&source, keep.join("pattern.mp4")).unwrap();
        std::fs::copy(input_path(&source), keep.join("pattern.bspinput")).unwrap();
    }
    let shipped = ExportPreset::shipped();
    for name in presets.split(',') {
        let preset = shipped.iter().find(|preset| preset.id.as_str() == name);
        for round in 0..rounds {
            let destination = dir.join(&format!("out-{name}-{round}.mp4"));
            let job = match preset {
                Some(preset) => preset_job(&source, destination.clone(), preset, preset.codec),
                None => Job {
                    overlay: preset_job(&source, destination.clone(), &shipped[0], codec).overlay,
                    ..overlay_job(&source, destination.clone())
                },
            };
            let mut peak = (0u64, 0u64);
            let report = run(&job, &QpcClock, &Control::new(), &mut |_| {
                let (private, working) = crate::clips::platform::probes::process_memory();
                peak = (peak.0.max(private), peak.1.max(working));
            })
            .unwrap();
            print_speed(&format!("{name} {round}"), &job, &report, (decoded, peak));
            if let Some(keep) = &keep {
                std::fs::copy(&destination, keep.join(format!("out-{name}.mp4"))).unwrap();
            }
            std::fs::remove_file(&destination).unwrap();
        }
    }
}

/// One line of [`export_speed_against_real_time`]: `decoded` is the clip's frames, `peak` the
/// process's largest private bytes and working set as the progress saw them.
fn print_speed(name: &str, job: &Job, report: &Report, (decoded, peak): (u32, (u64, u64))) {
    let Timings { decode, paint, scale, encode, mix, write } = report.timings;
    let passes = f64::from(report.passes);
    #[expect(clippy::cast_precision_loss, reason = "a frame count")]
    let per_encoded = |span: TimeSpan| span.as_secs_f64() * 1e3 / (report.frames as f64 * passes);
    let per_decoded = decode.as_secs_f64() * 1e3 / (f64::from(decoded) * passes);
    let Plan { size, frame_rate, video_bitrate, .. } = report.plan;
    let limit = match job.video {
        Video::Preset { limit: Limit::Size(limit), .. } => limit.as_bytes(),
        _ => 0,
    };
    // What stands beside the video in the file, and so the first pass's size as the fit loop
    // reckoned it (a little above the file it would have been: the container's bound).
    let last = report.pass_bytes[usize::from(report.passes) - 1];
    let first = report.pass_bytes[0] + (report.bytes.as_bytes() - last);
    eprintln!(
        "export {name}: {size} at {} fps and {video_bitrate}; {} frames of {:.2} s in {:.2} s, \
         {:.2}x real time; decode {per_decoded:.2} ms per decoded frame; per encoded frame: \
         paint {:.2} ms, scale {:.2} ms, encode {:.2} ms; mix {:.2} s; write {:.2} s; {} \
         rasters; {} bytes in {} pass(es), the first pass {first} bytes of a limit of {limit}; \
         peak {} MB private, {} MB working set",
        frame_rate.rounded(),
        report.frames,
        report.duration.as_secs_f64(),
        report.elapsed.as_secs_f64(),
        report.duration.as_secs_f64() / report.elapsed.as_secs_f64(),
        per_encoded(paint),
        per_encoded(scale),
        per_encoded(encode),
        mix.as_secs_f64(),
        write.as_secs_f64(),
        report.rasters,
        report.bytes.as_bytes(),
        report.passes,
        peak.0 / 1_000_000,
        peak.1 / 1_000_000,
    );
}
