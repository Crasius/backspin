//! The export end to end, on pattern clips and made-up layers only (`bsp_media::test_support`):
//! never a clip of the user's.
//!
//! Without a graphics card, in the default test run:
//! - [`the_decode_hands_on_each_frame_the_pick_shows_from_the_keyframe_before_the_part`]
//!   runs the decode on `bsp_decode`'s pattern backend, which decodes nothing and checks
//!   the decode contract: the cut, the pick and a second pass on the same decoder.
//! - [`a_clip_the_graphics_card_does_not_decode_fails_with_the_decoders_refusal`] holds each
//!   refusal at the decoder's open as the export's failure and cause.
//! - [`a_mixed_track_holds_each_kept_track_at_its_gain_from_the_parts_first_sample`]: the mix
//!   on the fixture's two sine tracks, decoded again and held against the clip's own sound.
//! - [`the_written_file_holds_the_part_to_the_frame_and_a_mixed_track_that_hides_nothing`] and
//!   [`a_cut_writes_frames_of_one_length_and_a_cancel_leaves_no_file`]: the file a pass and the
//!   sound become, read back with `bsp_media`'s parser. The encoder is stood in for by the
//!   fixture's own AV1 frames in the spool.
//!
//! With one (a D3D11 device, its vendor's hardware encoder and its decoder), ignored by default;
//! they open no window, and every frame they read back is decoded by the card:
//! - [`an_exported_clip_holds_the_overlay_at_its_places_and_the_clips_own_sound`]: "Save with
//!   overlay". The exported file is decoded again and three of its frames are held against the
//!   clip's own frames with the layers painted on them, inside each one and outside both; the
//!   audio samples are the clip's, byte for byte, at the clip's times.
//! - [`every_shipped_preset_exports_in_every_codec_the_card_offers`]: one export per codec and
//!   shipped preset from a 1440p clip at 120 fps, the result probed and its first frame held
//!   against the clip's, scaled.
//! - [`a_full_chroma_clip_exports_with_a_preset_as_420`]: a 4:4:4 clip through a preset in every
//!   codec, `ffprobe` reading 4:2:0, its first frame's luma and chroma held against the clip's.
//! - [`an_exported_part_holds_its_frames_to_the_frame`]: a part of the clip, each frame of the
//!   result nearest to the clip's frame at its place, not to a neighbour. The same of clips that are
//!   stored in another order than they are shown in
//!   ([`an_exported_part_of_a_reordered_clip_holds_its_frames_to_the_frame`]).
//!
//! The export's speed is measured in `speed_measure`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use backspin_contract::drawing::{Color, Drawing};
use bsp_decode::{Decoder, Gpu, test_support as decode_support};
use bsp_draw::layer::{Painted, Painter};
use bsp_draw::reel::{Reader, Reel, Stands, Stretch, Writer};
use bsp_gpu::{
    Adapter, AdapterChoice, Colour, Composer, Composition, GpuDevice, Layer, list_adapters,
};
use bsp_media::test_support::{self, AAC_FRAME, TempDir, fixture, frames};
use bsp_media::{
    AudioDecoder, Frame, MediaError, Mp4File, Plane, SampleMeta, SampleSource, SourcedClip,
    SourcedTrack, Track, TrackSpec, VideoSpec,
};
use bsp_model::clip::{AudioTrackKind, Trim, VideoCodec};
use bsp_model::settings::{ExportPreset, Limit, Plan, RateControl};
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_model::units::{Bitrate, ByteSize, FrameRate, FrameSize};

use super::pass::beside::Packets;
use super::pass::card::{Card, line_of};
use super::pass::encode::{Stage, Stream};
use super::pass::{decode, opened, room_of};
use super::pick::Pick;
use super::platform::{Event as Ended, Line};
use super::spool::{Spool, SpoolReader};
use super::*;
use crate::frame::encode::seam;

/// An export with none before it in its process.
fn run(
    job: &Job,
    clock: &dyn Clock,
    control: &Control,
    told: &mut dyn FnMut(Event),
) -> Result<Report, ExportError> {
    super::run(job, &mut IdleCard::default(), clock, control, told)
}

const WHITE: Color = Color::Rgba(255, 255, 255, 255);
const DARK: Color = Color::Rgba(20, 30, 60, 255);
/// Where the two layers of [`layers`] stand on the fixture's picture of 320 by 180.
const PAD: Area = [28, 54, 100, 126];
const KEY: Area = [204, 70, 244, 110];

/// What two add-ons draw over a clip, as the app writes it for an export: a dark pad that always
/// shows, and a key that is white for twenty frames and dark for twenty.
fn layers(dir: &TempDir) -> PathBuf {
    layers_and(dir, Vec::new())
}

/// The same with `films` of the user's.
fn layers_and(dir: &TempDir, films: Vec<bsp_draw::reel::Film>) -> PathBuf {
    let path = dir.join("layers.bin");
    let file = std::fs::File::create(&path).unwrap();
    let reel = Reel { size: [320.0, 180.0], rate: [test_support::FPS, 1], layers: 2, films };
    let mut writer = Writer::new(file, &reel).unwrap();
    let plate = |side, fill| Drawing::new(side, side).rect([0.0; 2], [side; 2], 4.0, fill);
    let pad = (0..120).map(|_| plate(72.0, DARK)).collect();
    let key = |frame: u32| plate(40.0, if (frame / 20).is_multiple_of(2) { WHITE } else { DARK });
    let key = (0..120).map(key).collect();
    for (layer, middle, side, frames) in [(0, [0.2, 0.5], 72.0, pad), (1, [0.7, 0.5], 40.0, key)] {
        let stands = Stands { middle, size: [side; 2] };
        writer.add(&Stretch { layer, stands, first: 0, frames }).unwrap();
    }
    writer.finish().unwrap();
    path
}

/// The fixture clip with one audio track per entry of `kinds`.
fn pattern_clip(dir: &TempDir, kinds: &[AudioTrackKind]) -> PathBuf {
    let path = dir.join("clip.mp4");
    test_support::write_clip(&path, kinds, None);
    path
}

/// A clock that stands still: only an encoder that takes nothing for 10 s would end an export.
fn still() -> ManualClock {
    ManualClock::new(Timestamp::default(), WallTime::default())
}

/// A clock whose every reading is [`TOLD_EVERY`] after the one before, so an export tells its
/// progress after each frame.
pub(super) struct Stepping(pub ManualClock);

impl Clock for Stepping {
    fn now(&self) -> Timestamp {
        self.0.advance(TOLD_EVERY);
        self.0.now()
    }

    fn wall_now(&self) -> WallTime {
        self.0.wall_now()
    }
}

/// "Save with overlay" of `source` into `destination`.
fn overlay_job(source: &Path, destination: PathBuf, layers: PathBuf) -> Job {
    Job {
        source: source.to_path_buf(),
        destination,
        range: None,
        video: Video::AsSource,
        sound: Sound::Copy { keep: Vec::new() },
        layers: Some(layers),
        adapter: None,
    }
}

/// A picture as the tests hold one against another: 4:2:0, its chroma as pairs of U and V.
#[derive(Clone)]
struct Shown {
    width: usize,
    luma: Vec<u8>,
    chroma: Vec<u8>,
}

fn byte(value: f32) -> u8 {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped before")]
    let byte = value.round().clamp(0.0, 255.0) as u8;
    byte
}

/// The mean of each of `to` by `to_height` areas of a plane of `width` values a row, `step` of them
/// to a pixel.
fn areas(plane: &[u8], (width, step): (usize, usize), (to, to_height): (usize, usize)) -> Vec<u8> {
    let (columns, rows) = (width / step, plane.len() / width);
    let span = |at: usize, from: usize, to: usize| at * from / to..((at + 1) * from).div_ceil(to);
    let mean = |x: usize, y: usize, channel: usize| {
        let area = span(y, rows, to_height)
            .flat_map(|row| span(x, columns, to).map(move |column| row * width + column * step));
        let values = area.map(|at| usize::from(plane[at + channel]));
        let (sum, count) = values.fold((0, 0), |(sum, count), value| (sum + value, count + 1));
        u8::try_from((sum + count / 2) / count).unwrap()
    };
    let pixels = (0..to_height).flat_map(|y| (0..to).map(move |x| (x, y)));
    pixels.flat_map(|(x, y)| (0..step).map(move |channel| mean(x, y, channel))).collect()
}

impl Shown {
    /// `frame` with the chroma the export makes of it: of 4:4:4 the mean of each two by two block.
    fn of(frame: &Frame) -> Self {
        let plane = |name| {
            let plane = frame.plane(name).unwrap();
            let rows = plane.data.chunks(plane.stride).take(plane.height);
            rows.flat_map(|row| row[..plane.width].to_vec()).collect::<Vec<u8>>()
        };
        let (width, height) = (frame.width(), frame.height());
        let [u, v] = [Plane::U, Plane::V].map(plane);
        let pairs: Vec<u8> = u.iter().zip(&v).flat_map(|(u, v)| [*u, *v]).collect();
        let is_full = u.len() == width * height;
        let half = (width / 2, height / 2);
        let chroma = if is_full { areas(&pairs, (width * 2, 2), half) } else { pairs };
        Self { width, luma: plane(Plane::Y), chroma }
    }

    /// The picture at another size, each pixel the mean of the area it covers.
    fn at(&self, width: usize, height: usize) -> Self {
        let luma = areas(&self.luma, (self.width, 1), (width, height));
        let chroma = areas(&self.chroma, (self.width, 2), (width / 2, height / 2));
        Self { width, luma, chroma }
    }

    /// What stands at `area`.
    fn part(&self, [left, top, right, bottom]: Area) -> Self {
        let cut = |plane: &[u8], (top, bottom): (usize, usize)| {
            let rows = plane.chunks_exact(self.width).take(bottom).skip(top);
            rows.flat_map(|row| row[left..right].to_vec()).collect()
        };
        let luma = cut(&self.luma, (top, bottom));
        Self { width: right - left, luma, chroma: cut(&self.chroma, (top / 2, bottom / 2)) }
    }

    /// Lays `layer` over the luma.
    fn lay(&mut self, layer: Painted<'_>) {
        let [left, top] = layer.origin.map(|at| at as usize);
        let rows = layer.pixels.chunks_exact(layer.size[0] as usize * 4);
        for (row, pixels) in self.luma.chunks_exact_mut(self.width).skip(top).zip(rows) {
            for (under, pixel) in row[left..].iter_mut().zip(pixels.as_chunks::<4>().0) {
                let [red, green, blue, alpha] = pixel.map(f32::from);
                let grey = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
                let own = 16.0 * alpha / 255.0 + 219.0 / 255.0 * grey;
                *under = byte(own + f32::from(*under) * (255.0 - alpha) / 255.0);
            }
        }
    }
}

/// The presented frames `wanted` of the clip at `path`, decoded on the high-performance adapter,
/// the one the tests' exports run on.
fn decoded(path: &Path, wanted: &[usize]) -> Vec<Shown> {
    let clip = Clip::open(path, None).unwrap();
    let gpu = Gpu::of(AdapterChoice::HighPerformance).unwrap();
    let decoder = opened(Decoder::open(&gpu, &clip.spec.config, room_of(&clip)));
    let mut decoder = decoder.unwrap_or_else(|error| panic!("the card decodes it: {error}"));
    let last = clip.first + wanted.iter().max().copied().unwrap_or(0);
    let clip = Clip { last: last.min(clip.last), ..clip };
    let mut pictures: Vec<Option<Shown>> = wanted.iter().map(|_| None).collect();
    let control = Control::new();
    let played = control.on_the_card(&mut None::<()>, |files, turn, _| {
        let pick = Pick::every(clip.frames());
        decode((&clip, false), &pick, &mut decoder, (files, turn), &mut |number, frame| {
            if let Some(slot) = wanted.iter().position(|wanted| *wanted == number) {
                pictures[slot] = Some(Shown::of(&frame.into_host()?));
            }
            Ok(())
        })
    });
    played.unwrap();
    pictures.into_iter().map(|picture| picture.expect("every wanted frame decodes")).collect()
}

/// The mean difference of the chroma of `a` and `b`, in code values.
fn chroma_difference(a: &Shown, b: &Shown) -> f64 {
    let sum: u64 = a.chroma.iter().zip(&b.chroma).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    #[expect(clippy::cast_precision_loss, reason = "sums over one small picture")]
    let mean = sum as f64 / a.chroma.len().max(1) as f64;
    mean
}

#[test]
fn the_decode_hands_on_each_frame_the_pick_shows_from_the_keyframe_before_the_part() {
    static DRAWN: AtomicUsize = AtomicUsize::new(0);
    let dir = TempDir::new("export-decode");
    let source = pattern_clip(&dir, &[]);
    // Frames 35 to 64: five frames after the clip's second keyframe.
    let range = Some(Trim { start: frames(35), end: frames(64) });
    let clip = Clip::open(&source, range).unwrap();
    assert!(clip.key < clip.first, "the part starts after a keyframe: {}", clip.first);
    // Half the rate: every second frame of the part.
    let (starts, end) = clip.starts();
    let rate = FrameRate::fps(test_support::FPS / 2);
    let pick = Pick::at_rate(&starts, end, clip.track.timescale(), rate);
    let shown: Vec<usize> = (0..clip.frames()).filter(|frame| pick.shows(*frame) > 0).collect();
    assert_eq!(shown.len(), 15);
    // The pattern backend fails a send that breaks the contract (a sample before the header or the
    // keyframe, a gap).
    let gpu = decode_support::counting(&DRAWN);
    let mut decoder = Decoder::open(&gpu, &clip.spec.config, room_of(&clip)).unwrap();
    // The second pass of a size's fit loop runs on the same decoder, flushed.
    for again in [false, true] {
        let mut got = Vec::new();
        let control = Control::new();
        let done = control.on_the_card(&mut None::<()>, |files, turn, _| {
            decode((&clip, again), &pick, &mut decoder, (files, turn), &mut |number, frame| {
                got.push((number, frame.into_host()?));
                Ok(())
            })
        });
        done.unwrap();
        let numbers: Vec<usize> = got.iter().map(|(number, _)| *number).collect();
        assert_eq!(numbers, shown, "pass after another: {again}");
        // The frames between the keyframe and the part, and those the rate leaves out, are
        // decoded but never leave the decoder.
        assert_eq!(DRAWN.swap(0, Ordering::Relaxed), shown.len(), "pass after another: {again}");
        let (width, height) = (clip.spec.width as usize, clip.spec.height as usize);
        for (number, picture) in &got {
            let sample = i64::try_from(clip.first + number).unwrap();
            let wanted = decode_support::picture(width, height, 8, false, sample);
            let wanted = Shown::of(&wanted.into_frame().unwrap());
            let picture = Shown::of(picture);
            assert!(picture.luma == wanted.luma, "frame {number}: its sample's luma");
            assert!(picture.chroma == wanted.chroma, "frame {number}: its sample's chroma");
        }
    }
}

#[test]
fn a_clip_the_graphics_card_does_not_decode_fails_with_the_decoders_refusal() {
    let dir = TempDir::new("export-decode-refused");
    let full = dir.join("full.mp4");
    test_support::write_full_chroma_clip(&full);
    let clip = Clip::open(&full, None).unwrap();
    let refusal = DecodeError::Refused {
        codec: VideoCodec::Hevc,
        full_chroma: true,
        bit_depth: 8,
        why: Refusal::FullChroma,
    };
    let refusing = decode_support::refusing(refusal);
    let Err(failed) = opened(Decoder::open(&refusing, &clip.spec.config, room_of(&clip))) else {
        panic!("{refusal}: the open is refused");
    };
    assert!(matches!(failed, ExportError::Decode(error) if error == refusal), "{failed}");
    assert_eq!(failed.cause(), Cause::Undecodable(refusal));
}

/// A rectangle of a picture: left, top, right, bottom in pixels.
type Area = [usize; 4];

/// The mean difference of the luma of `a` and `b` inside `area` (or outside every one of
/// `areas` with `inside` false), in code values.
fn luma_difference(a: &Shown, b: &Shown, areas: &[Area], inside: bool) -> f64 {
    let width = a.width;
    let (mut sum, mut count) = (0u64, 0u64);
    for (at, (a, b)) in a.luma.iter().zip(&b.luma).enumerate() {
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
fn mean_luma(picture: &Shown, [left, top, right, bottom]: Area) -> f64 {
    let rows = picture.luma.chunks_exact(picture.width).skip(top).take(bottom - top);
    let values = rows.flat_map(|row| &row[left..right]);
    let (sum, count) =
        values.fold((0u64, 0u64), |(sum, count), v| (sum + u64::from(*v), count + 1));
    #[expect(clippy::cast_precision_loss, reason = "sums over one small picture")]
    let mean = sum as f64 / count.max(1) as f64;
    mean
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
    let watch = (&still() as &dyn Clock, &Control::new());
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
    let ended = mix::mix(&clip, &[], rate, (&still(), &cancelled), &mut |_, _| {});
    assert!(matches!(ended, Err(ExportError::Cancelled)));
}

#[test]
fn a_drive_without_room_for_the_file_and_its_spool_is_full_before_the_work_begins() {
    let dir = TempDir::new("export-room");
    let clip = Clip::open(&pattern_clip(&dir, &[]), None).unwrap();
    let target = Target::resolve(&Video::AsSource, &Sound::Copy { keep: Vec::new() }, &clip);
    let target = target.unwrap();
    let needed = target.plan.bytes.as_bytes() * 2;
    let ask = |target: &Target, free| spool::has_room(target, Ok(ByteSize::from_bytes(free)));
    assert!(ask(&target, needed).is_ok());
    let full = ask(&target, needed - 1).unwrap_err();
    assert_eq!(full.cause(), Cause::DiskFull);
    let quality = Target { quality: Some(30), ..target.clone() };
    assert!(ask(&quality, 0).is_ok(), "its size is not known before");
    assert!(spool::has_room(&target, Err(std::io::ErrorKind::Unsupported.into())).is_ok());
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
    let tracks = Tracks::read(&sound, &clip, (&still(), &control), 30, &mut told).unwrap();
    let reader = spooled(&destination, 30..60);
    let video_bytes = reader.bytes();
    let encoded = Encoded { spec: fixture().video.clone(), reader };
    let progress = Progress { step: Step::Writing, pass: 1, frames_done: 0, frames: 30 };
    let file = NewFile { clip: &clip, target: &target, tracks: &tracks, progress };
    let watch = (&still() as &dyn Clock, &control, &mut IdleCard::default());
    let summary = file.write(encoded, &destination, watch, &mut told).unwrap();
    let reading = Progress { step: Step::Reading, pass: 1, frames_done: 30, frames: 30 };
    assert_eq!(heard.last(), Some(&Event::Progress(reading)), "the mix told its end");
    assert_eq!(files_in(&dir), ["clip.mp4", "part - Preset.mp4"], "the new file and no temp file");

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
    let tracks = Tracks::read(&sound, &clip, (&still(), &control), 45, &mut |_| {}).unwrap();
    let TrackSpec::Video(video) = fixture().video.clone() else { panic!("the fixture's video") };
    let spec = TrackSpec::Video(VideoSpec { frame_rate: rate, ..video });
    let progress = Progress { step: Step::Writing, pass: 1, frames_done: 0, frames: 45 };
    let file = NewFile { clip: &clip, target: &target, tracks: &tracks, progress };

    // Cancelled while it writes: nothing stays, not the part file either.
    let cancelled = Control::new();
    cancelled.cancel();
    let encoded = Encoded { spec: spec.clone(), reader: spooled(&destination, 0..45) };
    let watch = (&still() as &dyn Clock, &cancelled, &mut IdleCard::default());
    assert!(file.write(encoded, &destination, watch, &mut |_| {}).is_err());
    assert_eq!(files_in(&dir), ["clip.mp4"]);

    // Paused while it writes, it waits before the next sample.
    let encoded = Encoded { spec, reader: spooled(&destination, 0..45) };
    let (paused, is_paused) = mpsc::channel();
    let seen = &Mutex::new(Vec::new());
    let control = &control;
    let summary = std::thread::scope(|scope| {
        scope.spawn(move || {
            is_paused.recv().unwrap();
            seen.lock().unwrap().push(0);
            control.resume();
        });
        let watch = (&Stepping(still()) as &dyn Clock, control, &mut IdleCard::default());
        file.write(encoded, &destination, watch, &mut |event| {
            let Event::Progress(Progress { frames_done, .. }) = event else { return };
            seen.lock().unwrap().push(frames_done);
            if frames_done == 2 {
                control.pause();
                paused.send(()).unwrap();
            }
        })
    });
    let summary = summary.unwrap();
    assert_eq!(seen.lock().unwrap()[..4], [1, 2, 0, 3], "the third sample came after the pause");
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
    let dir = TempDir::new("export-e2e");
    let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone];
    let source = pattern_clip(&dir, &kinds);
    let destination = dir.join("clip (overlay).mp4");
    let job = overlay_job(&source, destination.clone(), layers(&dir));
    let mut heard = Vec::new();
    let report = run(&job, &still(), &Control::new(), &mut |event| heard.push(event))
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
        ["clip (overlay).mp4", "clip.mp4", "layers.bin"],
        "the new file and no temp file"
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

    // The picture, at three frames: the key is white at the first and the third.
    let wanted = [12, 36, 54];
    let (clean, exported) = (decoded(&source, &wanted), decoded(&destination, &wanted));
    let layers = std::fs::File::open(job.layers.as_ref().unwrap()).unwrap();
    let mut layers = Reader::new(std::io::BufReader::new(layers)).unwrap();
    let mut painters = [Painter::default(), Painter::default()];
    let mut key_luma = Vec::new();
    for ((number, clean), exported) in wanted.iter().zip(clean).zip(&exported) {
        let mut expected = clean.clone();
        let at = frames(i64::try_from(*number).unwrap()).as_hns() / 10;
        let whole = layers.reel().size;
        let shown = layers.at(u64::try_from(at).unwrap()).unwrap();
        for (painter, shown) in painters.iter_mut().zip(shown) {
            expected.lay(painter.paint(shown.unwrap(), whole, [320, 180]).unwrap());
        }
        for (name, layer) in [("pad", PAD), ("key", KEY)] {
            let changed = luma_difference(&expected, &clean, &[layer], true);
            let off = luma_difference(exported, &expected, &[layer], true);
            eprintln!("frame {number}: the {name} changes {changed:.1}, exported off by {off:.2}");
            // The encoder's loss at the clip's own bitrate, ours: a layer must be far nearer to its
            // painted picture than to the clip without it.
            assert!(changed > 4.0 && off < changed / 3.0, "frame {number}: {name} {off} {changed}");
        }
        let outside = luma_difference(exported, &clean, &[PAD, KEY], false);
        assert!(outside < 4.0, "frame {number}: the clip's picture: {outside}");
        key_luma.push(mean_luma(exported, KEY));
    }
    let [first, second, third] = key_luma[..] else { panic!("three frames") };
    assert!(first > second + 60.0 && third > second + 60.0, "the key: {key_luma:?}");

    assert_eq!(after.audio_tracks().count(), kinds.len());
    assert_sound(&before, &after, &video);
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

/// An NVIDIA card's textures have rows below the picture; an encoder that refuses them gets ones
/// without (`crate::frame::inputs`, Spare rows), and the file every picture.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter and its hardware encoder"]
fn an_export_whose_encoder_refuses_the_rows_below_the_picture_has_every_picture() {
    let dir = TempDir::new("export-rows");
    let source = pattern_clip(&dir, &[AudioTrackKind::Game]);
    let destination = dir.join("out.mp4");
    let job = overlay_job(&source, destination.clone(), layers(&dir));
    seam::refuse_spare_rows(true);
    let report = run(&job, &still(), &Control::new(), &mut |_| {}).expect("the export runs");
    seam::refuse_spare_rows(false);
    assert_eq!(report.frames, test_support::FRAMES as u64);
    let wanted = [0, 36];
    for (clean, exported) in decoded(&source, &wanted).iter().zip(decoded(&destination, &wanted)) {
        let outside = luma_difference(&exported, clean, &[PAD, KEY], false);
        assert!(outside < 4.0, "the clip's picture: {outside}");
    }
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter and its hardware encoder"]
fn a_cancelled_export_and_one_with_nothing_to_draw_leave_no_file() {
    let dir = TempDir::new("export-cancel");
    let source = pattern_clip(&dir, &[AudioTrackKind::Game]);
    let job = overlay_job(&source, dir.join("out.mp4"), layers(&dir));
    let kept = ["clip.mp4", "layers.bin"];
    // Cancelled before its first frame, with the encoder open and the spool made.
    let control = Control::new();
    control.cancel();
    let cancelled = run(&job, &still(), &control, &mut |_| {});
    assert!(matches!(cancelled, Err(ExportError::Cancelled)), "{cancelled:?}");
    assert_eq!(files_in(&dir), kept);
    // Cancelled while the file is written: the word comes with the writing's first progress.
    let control = Control::new();
    let late = run(&job, &still(), &control, &mut |event| {
        if matches!(event, Event::Progress(Progress { step: Step::Writing, .. })) {
            control.cancel();
        }
    });
    assert!(matches!(late, Err(ExportError::Cancelled)), "{late:?}");
    assert_eq!(files_in(&dir), kept);
    // Cancelled with every frame given and some of them still in the encoder.
    let control = Control::new();
    let last = run(&job, &Stepping(still()), &control, &mut |event| {
        let Event::Progress(Progress { step: Step::Encoding, frames_done, frames, .. }) = event
        else {
            return;
        };
        if frames_done == frames {
            control.cancel();
        }
    });
    assert!(matches!(last, Err(ExportError::Cancelled)), "{last:?}");
    assert_eq!(files_in(&dir), kept);
    // Paused after its first frames: the card is free for another export before it is resumed, and it
    // ends with every frame.
    let control = &Control::new();
    let (paused, heard) = mpsc::channel();
    let mut encoded = Vec::new();
    let resumed = std::thread::scope(|scope| {
        scope.spawn(move || {
            heard.recv().unwrap();
            let card = Gpu::of(AdapterChoice::HighPerformance).unwrap();
            let line = Line::take(&line_of(card.luid()), &Ended::new().unwrap()).unwrap();
            assert!(line.is_some(), "the paused export is off the card");
            control.resume();
        });
        run(&job, &Stepping(still()), control, &mut |event| {
            let Event::Progress(Progress { step: Step::Encoding, frames_done, .. }) = event else {
                return;
            };
            encoded.push(frames_done);
            if encoded.len() == 3 {
                control.pause();
                paused.send(()).unwrap();
            }
        })
    });
    assert_eq!(resumed.expect("a resumed export ends").frames, test_support::FRAMES as u64);
    assert_eq!(encoded[..5], [1, 2, 3, 1, 2], "the pass begins again after the pause");
    std::fs::remove_file(&job.destination).unwrap();
    // The layers are gone: refused before anything is opened. That a clip nothing is drawn over is
    // not sent here at all is the app's test (`overlay_walkthrough`).
    std::fs::remove_file(job.layers.as_ref().unwrap()).unwrap();
    let bare = run(&job, &still(), &Control::new(), &mut |_| {});
    assert!(matches!(bare, Err(ExportError::Layers(_))), "{bare:?}");
    assert_eq!(files_in(&dir), ["clip.mp4"]);
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter and its hardware encoder"]
fn an_export_leaves_its_device_to_the_next_which_takes_it_on_the_same_card_alone() {
    let dir = TempDir::new("export-idle");
    let source = pattern_clip(&dir, &[]);
    let job = overlay_job(&source, dir.join("out.mp4"), layers(&dir));
    let device_of =
        |idle: &IdleCard| idle.0.as_ref().map(|device| (Arc::as_ptr(device), device.luid()));
    let export = |idle: &mut IdleCard, control: &Control| {
        super::run(&job, idle, &still(), control, &mut |_| {}).map(|report| report.frames)
    };
    let mut idle = IdleCard::default();
    let on = &Control::new();
    assert_eq!(export(&mut idle, on).unwrap(), test_support::FRAMES as u64);
    let first = device_of(&idle).expect("the device stays");
    assert_eq!(export(&mut idle, on).unwrap(), test_support::FRAMES as u64);
    assert_eq!(device_of(&idle), Some(first), "the same one");
    // The settings named another card in between.
    for other in list_adapters().unwrap().iter().filter(|card| card.luid != first.1) {
        let adapter = Adapter::find(AdapterChoice::Luid(other.luid)).unwrap();
        idle = IdleCard(Some(Arc::new(GpuDevice::on(&adapter).unwrap())));
        assert_eq!(export(&mut idle, on).unwrap(), test_support::FRAMES as u64);
        assert_eq!(device_of(&idle).map(|device| device.1), Some(first.1), "{}", other.name);
    }
    // Cancelled as its pictures were made and the file was to be written.
    let cancelled = super::run(&job, &mut idle, &still(), on, &mut |event| {
        if matches!(event, Event::Progress(Progress { step: Step::Writing, .. })) {
            on.cancel();
        }
    });
    assert!(matches!(cancelled, Err(ExportError::Cancelled)), "{cancelled:?}");
    assert_eq!(device_of(&idle), None, "only an export that ended well leaves it");
    // One without a picture to make has no use for it, and one that fails keeps it from no game.
    let gone = Job { source: dir.join("gone.mp4"), ..job.clone() };
    for (job, is_made) in [(Job { video: Video::Keep, ..job.clone() }, true), (gone, false)] {
        idle = IdleCard(Some(Arc::new(GpuDevice::new(AdapterChoice::Luid(first.1)).unwrap())));
        let made = super::run(&job, &mut idle, &still(), &Control::new(), &mut |_| {});
        assert_eq!((made.is_ok(), device_of(&idle)), (is_made, None));
    }
}

/// The second pass opens an encoder of its own: when the card is gone by then, that failure is the
/// card's loss, which gets a new device, and not the encoder's.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter and its hardware encoder"]
fn a_card_that_goes_between_two_passes_is_lost_and_not_an_encoder_that_fails() {
    let dir = TempDir::new("export-card-goes");
    let source = pattern_clip(&dir, &[]);
    let clip = Clip::open(&source, None).unwrap();
    let target = Target::resolve(&Video::AsSource, &Sound::Copy { keep: Vec::new() }, &clip);
    let target = target.unwrap();
    // No encoder takes a picture of no width.
    let plan = Plan { size: FrameSize::new(0, 180), ..target.plan };
    let impossible = Target { plan, ..target.clone() };
    let (destination, clock) = (dir.join("out.mp4"), still());
    let passes = |target| Passes {
        clip: &clip,
        target,
        layers: None,
        films: &[],
        destination: &destination,
        adapter: None,
        clock: &clock,
    };
    let (passes, second) = (passes(&target), passes(&impossible));
    let mut seen = Vec::new();
    for is_gone in [false, true] {
        let made = Control::new().on_the_card(&mut None::<()>, |files, turn, _| {
            let on = (turn, IdleCard::default());
            let mut pipeline = Pipeline::open(&passes, Bitrate::from_mbps(4), on)?;
            let pass = |pipeline: &mut Pipeline, passes, number| {
                let (on, timings) = ((files, turn), &mut Timings::default());
                let at = (number, Bitrate::from_mbps(4));
                pipeline.pass(passes, at, on, (timings, &mut |_| {})).map(drop)
            };
            pass(&mut pipeline, passes, 1)?;
            if is_gone {
                pipeline.card.goes();
            }
            pass(&mut pipeline, second, 2)
        });
        seen.push(made.unwrap_err());
    }
    let [ExportError::Encoder(_) | ExportError::NoEncoder(_), ExportError::CardLost(_)] = &seen[..]
    else {
        panic!("{seen:?}");
    };
}

/// A moving pattern with fine detail, so the decoder and the encoder have work: a tile of
/// noise over a gradient, shifted by `frame` pixels, in grey.
fn pattern(pixels: &mut [u8], (width, height): (usize, usize), tile: &[u8], frame: usize) {
    for (y, row) in pixels.chunks_exact_mut(width * 4).enumerate() {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let noise = tile[((y + frame) % 256) * 256 + (x + frame * 3) % 256];
            let ramp = u8::try_from(x * 160 / width + y * 40 / height).unwrap();
            let grey = ramp / 2 + noise / 4;
            *pixel = [grey, grey, grey, 255];
        }
    }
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

/// Writes the pattern clip `clip` at `path`.
fn write_pattern_clip(path: &Path, clip: PatternClip) {
    let PatternClip { stream, seconds, sound } = clip;
    let (width, height) = (stream.width as usize, stream.height as usize);
    let frames = (stream.frame_rate.rounded() * seconds) as usize;
    let mut noise = 0x9E37_79B9_7F4A_7C15_u64;
    let tile: Vec<u8> = (0..256 * 256)
        .map(|_| {
            noise ^= noise << 13;
            noise ^= noise >> 7;
            noise ^= noise << 17;
            (noise >> 56) as u8
        })
        .collect();
    let size = FrameSize::new(stream.width, stream.height);
    let mut pixels = vec![0; width * height * 4];
    let made = Control::new().on_the_card(&mut None::<()>, |files, turn, _| {
        let card = Card::take(None, turn)?;
        let mut stage = Stage::open(stream, card.device())?;
        let header = stage.sequence_header()?;
        let packets = Packets::into_spool((path.to_path_buf(), stream.codec, frames), files, turn)?;
        let whole = Composition::whole(size, size, Colour::RECORDED);
        let mut composer = Composer::new(card.device(), whole)?;
        for frame in 0..frames {
            pattern(&mut pixels, (width, height), &tile, frame);
            let layer = Layer { origin: [0; 2], size: [size.width, size.height], pixels: &pixels };
            composer.set_layer(card.device(), 0, Some(layer))?;
            stage.encode(
                |device, target| composer.compose(device, None, None, target),
                &packets,
                (&still(), turn),
            )?;
        }
        stage.finish(&packets, (&still(), turn))?;
        Ok((header, packets.finish()?))
    });
    let (header, mut reader) = made.unwrap();
    let spec = VideoSpec::from_encoder(stream.codec, &header, stream.frame_rate).unwrap();
    let spec = TrackSpec::Video(spec);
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
    let tone: Vec<SampleMeta> = (0..packets)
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
    tracks.extend(specs.iter().map(|spec| SourcedTrack { spec, samples: &tone }));
    let clip = SourcedClip { tracks: &tracks, window: None, created: None };
    clip.write(path, &mut PatternSamples(&mut reader)).unwrap();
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
    layers: PathBuf,
) -> Job {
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
        layers: preset.overlay.then_some(layers),
        adapter: None,
    }
}

/// What a finished preset export must be, read back from its file.
fn assert_exported(job: &Job, report: &Report, codec: VideoCodec, source_first: &Shown) {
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
    let (width, height) = (spec.width as usize, spec.height as usize);
    let wanted = source_first.at(width, height);
    // Away from the layers, which the export paints and the clip's own frame lacks:
    // the top fifth of the picture.
    let top = [0, 0, width, height / 5];
    let off = luma_difference(&exported[0], &wanted, &[top], true);
    eprintln!("    first frame off by {off:.2} code values in its top fifth");
    assert!(off < 12.0, "the clip's picture, scaled: off by {off}");
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter, its hardware encoder and decoder; \
            release mode, `cargo test --release`: the debug build draws its 1440p clip unoptimised"]
fn every_shipped_preset_exports_in_every_codec_the_card_offers() {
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
            let job = preset_job(&source, dir.join(&name), preset, codec, layers(&dir));
            let mut heard = Vec::new();
            let exported = run(&job, &still(), &Control::new(), &mut |event| heard.push(event));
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
            assert!(steps(Step::Encoding) && steps(Step::Writing));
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
    let job =
        preset_job(&source, dir.join("bare.mp4"), &presets[2], VideoCodec::H264, layers(&dir));
    let job = Job { layers: None, ..job };
    let bare = run(&job, &still(), &Control::new(), &mut |_| {}).expect("without a layer");
    assert_eq!((bare.rasters, bare.frames), (0, 120));
    assert_eq!(bare.plan.size.height, 1080, "Compact: the smaller picture");
}

/// A re-encode in place: every sound track copied as bytes, the picture and the frame
/// rate cut to the template's, at constant quality or at a bitrate, every frame's time kept
/// where the rate stays; a 4:4:4 clip is refused, since the result is a library clip.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter, its hardware encoder and decoder; \
            release mode, `cargo test --release`: the debug build draws its 1440p clip unoptimised"]
fn a_re_encode_keeps_every_sound_track_and_cuts_the_picture_to_the_template() {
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
                layers: None,
                adapter: None,
            };
            let report = match run(&job, &still(), &Control::new(), &mut |_| {}) {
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
        layers: None,
        adapter: None,
    };
    let refused = run(&job, &still(), &Control::new(), &mut |_| {});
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
    let dir = TempDir::new("export-full-chroma");
    let source = dir.join("full.mp4");
    test_support::write_full_chroma_clip(&source);
    // The clip's first frame as the GPU decodes it, made 4:2:0 by the export's own rule.
    let source_first = decoded(&source, &[0]).remove(0);
    let preset = &ExportPreset::shipped()[0];
    let mut made = 0;
    for codec in [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1] {
        let name = format!("full - {} {}.mp4", preset.name, codec.label());
        let job = preset_job(&source, dir.join(&name), preset, codec, layers(&dir));
        // The whole picture is held against the clip's.
        let job = Job { layers: None, ..job };
        let report = match run(&job, &still(), &Control::new(), &mut |_| {}) {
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
    let job = overlay_job(&source, dir.join("o.mp4"), layers(&dir));
    let refused = run(&job, &still(), &Control::new(), &mut |_| {});
    assert!(matches!(refused, Err(ExportError::FullChroma)), "{refused:?}");
}

#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter, its hardware encoder and decoder"]
fn an_exported_part_holds_its_frames_to_the_frame() {
    let dir = TempDir::new("export-part");
    let source = pattern_clip(&dir, &[AudioTrackKind::Game]);
    let destination = dir.join("part.mp4");
    // Frames 30 to 59 at the clip's own codec and size, without a layer.
    let whole = overlay_job(&source, destination.clone(), layers(&dir));
    let job = Job { range: Some(second_part()), layers: None, ..whole };
    let report = run(&job, &still(), &Control::new(), &mut |_| {}).expect("the export runs");
    assert_eq!(report.frames, 30);
    let all: Vec<usize> = (0..test_support::FRAMES).collect();
    assert_part(&destination, 30..60, &decoded(&source, &all));
}

/// The file at `part` holds the frames `of` of `clip`, each one nearer to its own than to those beside it.
fn assert_part(part: &Path, of: std::ops::Range<usize>, clip: &[Shown]) {
    let numbers: Vec<usize> = (0..of.len()).collect();
    for (at, exported) in of.zip(decoded(part, &numbers)) {
        let off = |frame: usize| luma_difference(&exported, &clip[frame], &[], false);
        let (own, before, after) = (off(at), off(at - 1), off(at + 1));
        assert!(
            own < before && own < after,
            "{}: the clip's frame {at}: off by {own:.2}, its neighbours {before:.2} and {after:.2}",
            part.display()
        );
    }
}

/// Clips other programs wrote (`bsp-decode/tests/fixtures/README.md`, The foreign clips), which are stored in
/// another order than they are shown in. The part begins among the pictures that are shown before a
/// keyframe and stored behind it.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter, its hardware encoder and decoder"]
fn an_exported_part_of_a_reordered_clip_holds_its_frames_to_the_frame() {
    let dir = TempDir::new("export-reordered");
    let tested = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let clips = Path::new(&tested).join("../bsp-decode/tests/fixtures/foreign");
    let plain = decoded(&clips.join("h264-plain.mp4"), &(0..24).collect::<Vec<_>>());
    for name in ["h264-open.mp4", "hevc-open.mp4", "hevc-b.mp4"] {
        let whole = overlay_job(&clips.join(name), dir.join(name), layers(&dir));
        let range = Some(Trim { start: frames(10), end: frames(19) });
        let job = Job { range, layers: None, ..whole };
        let report = run(&job, &still(), &Control::new(), &mut |_| {}).expect("the export runs");
        assert_eq!(report.frames, 10, "{name}");
        assert_part(&job.destination, 10..20, &plain);
    }
}

/// The films over a clip.
#[path = "films_tests.rs"]
mod films;

/// The export's speed.
#[path = "speed_measure.rs"]
mod speed;
