//! The player on the real adapter's decoder (ignored: `gpu`; run alone, `--ignored
//! --test-threads=1`, when the resource guard reports no game mode; rule `testing`): every codec
//! the recorder writes seeks, steps and plays from video memory with each frame bit for bit what
//! `FFmpeg` decodes (`bsp-decode/tests/fixtures/README.md`), the stills of a 4:4:4 clip keep its
//! colours, and the app's question what the decoder plays in 4:4:4 is answered.

use std::fmt::Write as _;

use bsp_decode::test_support::{Fixture, frame_md5s, md5s_of};
use bsp_media::test_support::{TempDir, frames, write_full_chroma_clip};
use bsp_model::time::TimeSpan;
use md5::{Digest, Md5};
use ui_player::{Samples, stills};

use crate::codecs::{FOREIGN, foreign, walk, walk_foreign, write_each};
use crate::support::Rig;

/// A picture's samples as `FFmpeg` hashes them: the planes in order, a byte per 8-bit sample.
fn ffmpeg_md5(samples: &Samples) -> String {
    let mut hasher = Md5::new();
    for sample in samples.luma.iter().chain(&samples.u).chain(&samples.v) {
        if samples.bit_depth > 8 {
            hasher.update(sample.to_le_bytes());
        } else {
            hasher.update([u8::try_from(*sample).unwrap()]);
        }
    }
    hasher.finalize().iter().fold(String::new(), |mut hex, byte| {
        write!(hex, "{byte:02x}").unwrap();
        hex
    })
}

#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn every_codec_seeks_steps_and_plays_from_the_gpu_bit_for_bit() {
    let dir = TempDir::new("gpu-codecs");
    let fixtures = [Fixture::Av1, Fixture::Hevc, Fixture::H264, Fixture::Hevc444];
    for ((name, path, _), fixture) in write_each(&dir).into_iter().zip(fixtures) {
        let expected = frame_md5s(fixture);
        let mut rig = Rig::open_on_hardware(&path);
        let shows = |rig: &Rig, index: usize| {
            let painted = rig.painted.lock().unwrap();
            assert_eq!(painted.uploads.last().map(|upload| upload.0), Some(index), "{name}");
            let samples = painted.samples.last().unwrap();
            assert_eq!(ffmpeg_md5(samples), expected[index], "{name} frame {index}");
        };
        walk(&mut rig, &shows);
        assert!(rig.painted.lock().unwrap().in_video_memory, "{name}");
    }
}

#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn a_clip_of_another_program_plays_from_the_gpu_bit_for_bit() {
    for name in FOREIGN {
        let path = foreign(name);
        let list = std::fs::read_to_string(path.with_extension("framemd5")).unwrap();
        let expected = md5s_of(&list);
        let mut rig = Rig::open_on_hardware(&path);
        let shows = |rig: &Rig, index: usize| {
            let painted = rig.painted.lock().unwrap();
            assert_eq!(painted.uploads.last().map(|upload| upload.0), Some(index), "{name}");
            let samples = painted.samples.last().unwrap();
            assert_eq!(ffmpeg_md5(samples), expected[index], "{name} frame {index}");
        };
        walk_foreign(&mut rig, &shows);
    }
}

#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn the_stills_of_a_full_chroma_clip_keep_its_colours() {
    let _hardware = ui_player::test_support::hardware();
    let dir = TempDir::new("gpu-full-chroma-stills");
    let path = dir.join("clip.mp4");
    write_full_chroma_clip(&path);
    let thumb = stills::thumbnail(&path, frames(31), TimeSpan::ZERO, 160).unwrap();
    assert_eq!((thumb.width, thumb.height), (160, 90));
    let exact = stills::thumbnail(&path, frames(35), frames(33), 160).unwrap();
    assert_ne!(exact, thumb, "behind an in point the frame itself is decoded");
    let strip = stills::filmstrip(&path, 4, 90).unwrap();
    assert_eq!(strip.len(), 4);
    assert_eq!(strip[3], thumb, "the last cell shows keyframe 30");
    // The pattern's Cr rises from left to right and its Cb does not: along a row red gains on
    // blue; a still with the chroma planes swapped would have blue gain on red.
    let red_over_blue = |x: usize| {
        let pixel = &thumb.pixels[(45 * 160 + x) * 4..];
        i32::from(pixel[0]) - i32::from(pixel[2])
    };
    let (left, right) = (red_over_blue(10), red_over_blue(150));
    assert!(right > left + 100, "red over blue {left} at the left, {right} at the right");
}

/// What the app asks before 4:4:4 is offered. It prints the driver's answer for this machine; the
/// only claim is that asking works wherever the decoder does.
#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn the_decoder_says_what_it_plays_in_full_chroma() {
    let _hardware = ui_player::test_support::hardware();
    let (name, support) = ui_player::hardware::full_chroma().unwrap();
    println!("4:4:4 on {name}: {support:?}");
    assert_ne!(name, "");
}
