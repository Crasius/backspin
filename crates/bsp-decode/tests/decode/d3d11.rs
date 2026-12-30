//! Windows' decoder interface on every card of the PC (ignored: `gpu`; run alone, `--ignored
//! --test-threads=1`, without game mode): every frame of each fixture codec matches `FFmpeg`'s hash
//! bit for bit, also after a seek's flush, while pictures before it are still held, and beside other
//! work on the same device. A card may refuse only what [`is_due`] does not ask of it.

use std::path::Path;
use std::sync::Arc;

use bsp_decode::stills::{Maker, Still};
use bsp_decode::test_support::{Fixture, frame_md5s, md5s_of};
use bsp_decode::{DecodeError, Decoded, Decoder, Gpu, download, full_chroma};
use bsp_gpu::{
    Adapter, AdapterChoice, Colour, Composer, Composition, GpuDevice, OutputFormat, OutputPool,
};
use bsp_media::codec::av1::Chroma;
use bsp_media::codec::nal::annex_b_units;
use bsp_media::{FrameData, RgbaImage};
use bsp_model::control::{CodecSupport, FullChroma};
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameSize;

use crate::support::{Clip, FIXTURES, md5_of};

/// Frames a test holds at once.
const FRAMES: usize = 4;

/// A device on every graphics card there is.
fn devices() -> Vec<Arc<GpuDevice>> {
    let adapters = bsp_gpu::list_adapters().unwrap();
    assert!(!adapters.is_empty(), "no graphics card: these tests have nothing to say");
    let on = |luid| GpuDevice::on(&Adapter::find(AdapterChoice::Luid(luid)).unwrap()).unwrap();
    adapters.iter().map(|adapter| Arc::new(on(adapter.luid))).collect()
}

/// Whether the card has to decode `clip`: the cards the recorder supports take all it writes, but
/// AMD's no 4:4:4.
fn is_due(device: &GpuDevice, clip: &Clip) -> bool {
    clip.config.info().chroma != Chroma::Yuv444 || device.adapter().vendor != 0x1002
}

/// Decodes the frames from the keyframe `from` on and gives `take` each one that is `wanted`.
fn play(
    decoder: &mut Decoder,
    clip: &Clip,
    from: usize,
    wanted: &dyn Fn(usize) -> bool,
    take: &mut dyn FnMut(usize, Decoded),
) {
    decoder.prime().unwrap();
    let start = std::iter::once(&clip.starts[from]).chain(&clip.frames[from + 1..]);
    for (index, data) in (from..).zip(start) {
        let frame = decoder.send(data, wanted(index)).unwrap();
        assert_eq!(frame.is_some(), wanted(index), "{index}: its picture");
        if let Some(frame) = frame {
            assert_eq!(frame.pts(), i64::try_from(index).unwrap());
            take(index, frame);
        }
    }
}

fn hash_of(frame: &Decoded) -> String {
    let Decoded::Texture { pts, picture } = frame else { panic!("the frames are textures") };
    md5_of(&download(picture, *pts).unwrap())
}

/// The hash of every frame from `from` on, by its sample.
fn decode_from(decoder: &mut Decoder, clip: &Clip, from: usize) -> Vec<String> {
    let mut hashes = vec![String::new(); clip.frames.len()];
    play(decoder, clip, from, &|_| true, &mut |index, frame| hashes[index] = hash_of(&frame));
    hashes
}

/// Decodes `clip` on `device` from its start and, after a seek's flush, from a later keyframe, and holds
/// every frame against `expected`; a card that does not take it says so.
fn check(device: &Arc<GpuDevice>, name: &str, clip: &Clip, expected: &[&str]) {
    let card = device.adapter_name();
    let mut decoder = match Decoder::on(device, &clip.config, clip.room(FRAMES)) {
        Ok(decoder) => decoder,
        Err(error @ DecodeError::Refused { .. }) => {
            assert!(!is_due(device, clip), "{card}: {name}: {error}");
            println!("{card}: {name}: {error}");
            return;
        }
        Err(error) => panic!("{card}: {name}: {error}"),
    };
    let hashes = decode_from(&mut decoder, clip, 0);
    let same = hashes.iter().zip(expected).filter(|(own, other)| own == other).count();
    println!("{card}: {name}: {same} of {} frames", expected.len());
    assert_eq!(hashes, expected, "{card}: {name}");
    let keyframe = clip.keyframes.iter().skip(1).position(|key| *key).unwrap() + 1;
    decoder.flush();
    let again = decode_from(&mut decoder, clip, keyframe);
    assert_eq!(again[keyframe..], expected[keyframe..], "{card}: {name} after the flush");
}

#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn every_frame_of_each_codec_matches_ffmpegs_hash_on_every_card_also_after_a_seek() {
    for device in devices() {
        for fixture in FIXTURES {
            check(&device, &format!("{fixture:?}"), &Clip::of(fixture), &frame_md5s(fixture));
        }
    }
}

/// The recorder asks for 4:4:4 where a card says it plays it, so what it says has to be what a clip gets.
#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn a_card_plays_the_full_chroma_it_says_it_plays() {
    let clip = Clip::of(Fixture::Hevc444);
    for adapter in bsp_gpu::list_adapters().unwrap() {
        let gpu = Gpu::of(AdapterChoice::Luid(adapter.luid)).unwrap();
        let said = full_chroma(&gpu.device().unwrap()).unwrap();
        println!("{}: {said:?}", adapter.name);
        let opened = Decoder::open(&gpu, &clip.config, clip.room(FRAMES));
        assert_eq!(said.hevc != CodecSupport::No, opened.is_ok(), "{}", adapter.name);
        // Windows names no profile for the others.
        assert_eq!(FullChroma { hevc: CodecSupport::No, ..said }, FullChroma::default());
    }
}

/// The clips in shapes that other programs write (`tests/fixtures/README.md`, The foreign clips), those
/// that are not refused before anything opens for them.
#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn every_frame_of_the_foreign_clips_matches_ffmpegs_hash_on_every_card() {
    let tested = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let folder = Path::new(&tested).join("tests/fixtures/foreign");
    let clips = [
        "h264-plain",
        "h264-slices",
        "h264-b",
        "h264-open",
        "h264-crop",
        "h264-gaps",
        "hevc-plain",
        "hevc-slices",
        "hevc-b",
        "hevc-open",
        "hevc-crop",
        "av1-hidden",
        "av1-ids",
        "av1-tiles",
        "av1-grain",
    ];
    let devices = devices();
    for name in clips {
        let path = folder.join(name);
        let list = std::fs::read_to_string(path.with_extension("framemd5")).unwrap();
        let clip = Clip::read(path.with_extension("mp4"));
        for device in &devices {
            check(device, name, &clip, &md5s_of(&list));
        }
    }
}

/// A picture is a copy of its own: the decoder goes on, uses every slot again and starts anew, and the
/// ones that are held stay what they were.
#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn a_picture_that_is_held_outlives_its_slot_and_a_seek_on_every_card() {
    for device in devices() {
        for fixture in FIXTURES {
            let (clip, expected) = (Clip::of(fixture), frame_md5s(fixture));
            if !is_due(&device, &clip) {
                continue;
            }
            let room = clip.room(FRAMES);
            let mut decoder = Decoder::on(&device, &clip.config, room).unwrap();
            let mut held = Vec::new();
            let apart = clip.frames.len() / FRAMES;
            let some = |index: usize| index.is_multiple_of(apart) && index / apart < FRAMES;
            play(&mut decoder, &clip, 0, &some, &mut |index, frame| held.push((index, frame)));
            decoder.flush();
            play(&mut decoder, &clip, 0, &|_| false, &mut |_, _| {});
            assert_eq!(held.len(), FRAMES);
            for (index, frame) in &held {
                let card = device.adapter_name();
                assert_eq!(hash_of(frame), expected[*index], "{card}: {fixture:?} {index}");
            }
        }
    }
}

/// Regression: each clip somebody went through had the driver make a decoder, which kept the window off the
/// device for 4 to 25 ms. A clip gets the one of the clip before it, whose last pictures are no part of its
/// own, and the device forgets it at a rest.
#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn a_clip_gets_the_decoder_of_the_one_that_closed_before_it_on_every_card() {
    for device in devices() {
        for fixture in FIXTURES {
            let (clip, expected) = (Clip::of(fixture), frame_md5s(fixture));
            if !is_due(&device, &clip) {
                continue;
            }
            let name = format!("{}: {fixture:?}", device.adapter_name());
            let open = || Decoder::on(&device, &clip.config, clip.room(FRAMES)).unwrap();
            let mut first = open();
            first.prime().unwrap();
            // Closed in the middle, with a picture somebody still looks at.
            let start = first.send(&clip.starts[0], true).unwrap().unwrap();
            first.send(&clip.frames[1], false).unwrap();
            drop(first);
            assert_eq!(device.decoders().kept(), 1, "{name}");
            let mut second = open();
            assert_eq!(device.decoders().kept(), 0, "{name}: a new one was made");
            assert_eq!(decode_from(&mut second, &clip, 0), expected, "{name}");
            assert_eq!(hash_of(&start), expected[0], "{name}: the picture of the first clip");
            drop((second, start));
            assert!(device.tidy().unwrap(), "{name}: the driver keeps memory");
            assert_eq!(device.decoders().kept(), 0, "{name}: at rest");
        }
    }
}

/// The app has one device for its window, its player and its stills, each on a thread of its own: two
/// decoders, stills and the export's drawing pass at once, and none changes what another makes.
#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn decoders_stills_and_drawing_share_a_device_on_every_card() {
    const ROUNDS: usize = 4;
    let clips =
        [Fixture::Av1, Fixture::H264].map(|fixture| (Clip::of(fixture), frame_md5s(fixture)));
    let stilled = Clip::of(Fixture::Hevc);
    for adapter in bsp_gpu::list_adapters().unwrap() {
        let gpu = Gpu::of(AdapterChoice::Luid(adapter.luid)).unwrap();
        let device = gpu.device().unwrap();
        let still = |maker: &mut Maker, at: i64| {
            let at = TimeSpan::from_millis(at * 500);
            maker.still(Still { path: &stilled.path, at, earliest: at, width: 160 }).unwrap()
        };
        let mut maker = Maker::on(gpu.clone());
        let alone = [0, 1, 2].map(|at| still(&mut maker, at));
        std::thread::scope(|scope| {
            for (clip, expected) in &clips {
                scope.spawn(|| {
                    let room = clip.room(FRAMES);
                    let mut decoder = Decoder::on(&device, &clip.config, room).unwrap();
                    for round in 0..ROUNDS {
                        let hashes = decode_from(&mut decoder, clip, 0);
                        assert_eq!(hashes, *expected, "{}: {round}", adapter.name);
                        decoder.flush();
                    }
                });
            }
            scope.spawn(|| {
                let mut maker = Maker::on(gpu.clone());
                for round in 0..ROUNDS * 8 {
                    let beside = [0, 1, 2].map(|at| still(&mut maker, at));
                    assert!(beside == alone, "{}: stills of round {round}", adapter.name);
                }
            });
            scope.spawn(|| {
                let size = FrameSize::new(640, 360);
                let whole = Composition::whole(size, size, Colour::RECORDED);
                let mut composer = Composer::new(&device, whole).unwrap();
                let pool = OutputPool::new(&device, size, OutputFormat::Nv12, 1).unwrap();
                let target = pool.acquire().unwrap();
                for _ in 0..ROUNDS * 200 {
                    composer.compose(&device, None, None, target.texture()).unwrap();
                }
            });
        });
    }
}

#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn a_still_of_each_codec_has_its_size_and_a_picture_on_every_card() {
    let at = TimeSpan::from_millis(900);
    for adapter in bsp_gpu::list_adapters().unwrap() {
        let gpu = Gpu::of(AdapterChoice::Luid(adapter.luid)).unwrap();
        for fixture in FIXTURES {
            let clip = Clip::of(fixture);
            if !is_due(&gpu.device().unwrap(), &clip) {
                continue;
            }
            let still = Still { path: &clip.path, at, earliest: at, width: 160 };
            let image = Maker::on(gpu.clone()).still(still).unwrap();
            let card = &adapter.name;
            assert_eq!((image.width, image.height), (160, 90), "{card}: {fixture:?}");
            let is_drawn = image.pixels.chunks(4).any(|pixel| pixel[..3] != [0, 0, 0]);
            assert!(is_drawn, "{card}: {fixture:?}");
        }
    }
}

/// How far two stills are apart where `part` lies in `whole`, from its pixel `[left, top]` on.
fn apart(whole: &RgbaImage, part: &RgbaImage, [left, top]: [usize; 2]) -> u64 {
    let row = |image: &RgbaImage, y: usize, from: usize| {
        let start = (y * image.width as usize + from) * 4;
        image.pixels[start..start + part.width as usize * 4].to_vec()
    };
    let rows = (0..part.height as usize).map(|y| (row(whole, y + top, left), row(part, y, 0)));
    let off = |(a, b): (Vec<u8>, Vec<u8>)| -> u64 {
        a.iter().zip(&b).map(|(a, b)| u64::from(a.abs_diff(*b))).sum()
    };
    rows.map(off).sum()
}

/// A still of a clip that is stored in another order than it is shown in, or is cropped, is the picture
/// shown then: nearer to the same one of the plain clip than to those beside it.
#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn a_still_of_a_foreign_clip_is_the_picture_shown_then_on_every_card() {
    let tested = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let folder = Path::new(&tested).join("tests/fixtures/foreign");
    let foreign = [
        ("h264-b", [0, 0]),
        ("h264-open", [0, 0]),
        ("hevc-open", [0, 0]),
        ("h264-crop", [6, 4]),
        ("hevc-crop", [6, 4]),
    ];
    for adapter in bsp_gpu::list_adapters().unwrap() {
        let mut maker = Maker::on(Gpu::of(AdapterChoice::Luid(adapter.luid)).unwrap());
        let mut stills = |name: &str| {
            let path = folder.join(name).with_extension("mp4");
            // Within each of the 24 frames, 30 a second.
            let at = (0..24).map(|frame| TimeSpan::from_hns((frame * 2 + 1) * 10_000_000 / 60));
            let mut still = |at| maker.still(Still { path: &path, at, earliest: at, width: 320 });
            at.map(|at| still(at).unwrap()).collect::<Vec<_>>()
        };
        let plain = stills("h264-plain");
        for (name, corner) in foreign {
            for (at, own) in stills(name).iter().enumerate() {
                let off = |other: usize| apart(&plain[other], own, corner);
                let beside = [at.wrapping_sub(1), at + 1].into_iter().filter(|at| *at < 24);
                let nearest = beside.map(off).min().unwrap();
                assert!(off(at) < nearest, "{}: {name}: frame {at}", adapter.name);
            }
        }
    }
}

/// A parameter set that came inside the stream does not outlive a seek: from its start the clip is
/// decoded with its own again.
#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn a_seek_starts_with_the_clips_own_parameter_sets_on_every_card() {
    let tested = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let path = Path::new(&tested).join("tests/fixtures/foreign/h264-plain.mp4");
    let list = std::fs::read_to_string(path.with_extension("framemd5")).unwrap();
    let clip = Clip::read(path);
    // The clip's picture parameter set with the other kind of entropy coding, behind its length.
    let set = annex_b_units(clip.config.decoder_header()).find(|nal| nal[0] & 0x1f == 8);
    let mut changed = set.unwrap().to_vec();
    changed[1] ^= 0x20;
    let sample = [&u32::try_from(changed.len()).unwrap().to_be_bytes()[..], &changed].concat();
    for device in devices() {
        let mut decoder = Decoder::on(&device, &clip.config, clip.room(FRAMES)).unwrap();
        decoder.prime().unwrap();
        assert!(decoder.send(&FrameData::of(0, sample.clone()), true).is_err());
        decoder.flush();
        let hashes = decode_from(&mut decoder, &clip, 0);
        assert_eq!(hashes, md5s_of(&list), "{}", device.adapter_name());
    }
}

/// The same with clips of any size and depth, which are too large for the repository: each `.mp4` of the
/// folder `BSP_DECODE_CLIPS` with the list `ffmpeg -f framemd5` made of it beside it
/// (`tests/fixtures/README.md`, The large clips).
#[test]
#[ignore = "gpu: needs a graphics card and clips; BSP_DECODE_CLIPS names their folder"]
fn every_frame_of_the_large_clips_matches_ffmpegs_hash_on_every_card() {
    let folder = std::env::var_os("BSP_DECODE_CLIPS").expect("BSP_DECODE_CLIPS");
    let files = std::fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().path());
    let mut clips: Vec<_> =
        files.filter(|path| path.extension().is_some_and(|own| own == "mp4")).collect();
    clips.sort();
    assert!(!clips.is_empty(), "no clip in the folder");
    let devices = devices();
    for path in clips {
        let list = std::fs::read_to_string(path.with_extension("framemd5")).unwrap();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let clip = Clip::read(path);
        for device in &devices {
            check(device, &name, &clip, &md5s_of(&list));
        }
    }
}
