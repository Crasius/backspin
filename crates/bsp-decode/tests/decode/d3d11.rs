//! Windows' decoder interface on every card of the PC (ignored: `gpu`; run alone, `--ignored
//! --test-threads=1`, without game mode): every frame of each fixture codec matches `FFmpeg`'s hash
//! bit for bit, also after a seek's flush.

use std::path::Path;
use std::sync::Arc;

use bsp_decode::test_support::{frame_md5s, md5s_of};
use bsp_decode::{DecodeError, Decoded, Decoder, EVERY, Output, download};
use bsp_gpu::{Adapter, AdapterChoice, GpuDevice};

use crate::support::{Clip, FIXTURES, md5_of};

/// Frames a test holds at once.
const FRAMES: usize = 4;

/// A device on every graphics card there is.
fn devices() -> Vec<Arc<GpuDevice>> {
    let adapters = bsp_gpu::list_adapters().unwrap();
    let on = |luid| GpuDevice::on(&Adapter::find(AdapterChoice::Luid(luid)).unwrap()).unwrap();
    adapters.iter().map(|adapter| Arc::new(on(adapter.luid))).collect()
}

fn keep(output: Output, hashes: &mut [String]) {
    let Some(Decoded::Texture { pts, picture }) = output.frame else {
        panic!("the frames are textures")
    };
    hashes[usize::try_from(pts).unwrap()] = md5_of(&download(&picture, pts).unwrap());
}

/// Sends the samples from `from` on and collects every frame's hash by its pts.
fn decode_from(decoder: &mut Decoder, clip: &Clip, from: usize) -> Vec<String> {
    let mut hashes = vec![String::new(); clip.samples.len()];
    decoder.prime().unwrap();
    for index in from..clip.samples.len() {
        decoder.send(&mut clip.sample(index), i64::try_from(index).unwrap(), EVERY).unwrap();
        while let Some(output) = decoder.receive(EVERY).unwrap() {
            keep(output, &mut hashes);
        }
    }
    while let Some(output) = decoder.drain(EVERY).unwrap() {
        keep(output, &mut hashes);
    }
    hashes
}

/// Decodes `clip` on `device` from its start and, after a seek's flush, from a later keyframe, and holds
/// every frame against `expected`; a card that does not take it says so.
fn check(device: &Arc<GpuDevice>, name: &str, clip: &Clip, expected: &[&str]) {
    let card = device.adapter_name();
    let mut decoder = match Decoder::on(device, &clip.config, FRAMES) {
        Ok(decoder) => decoder,
        Err(error @ DecodeError::Refused { .. }) => {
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
    decoder.flush().unwrap();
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
        "hevc-plain",
        "hevc-slices",
        "av1-hidden",
        "av1-ids",
        "av1-tiles",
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
