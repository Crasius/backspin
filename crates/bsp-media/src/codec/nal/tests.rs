use bsp_model::clip::VideoCodec;

use super::*;
use crate::codec::av1::{Chroma, ColorDescription};
use crate::codec::{Units, sample_of};

/// NVENC's parameter sets of a 2560x1440 session at 144 fps (`tests/fixtures/README.md`).
const H264_SETS: &[u8] = include_bytes!("../../../tests/fixtures/h264_1440p144_sets.bin");
const HEVC_SETS: &[u8] = include_bytes!("../../../tests/fixtures/hevc_1440p144_sets.bin");

const BT709: ColorDescription = ColorDescription { primaries: 1, transfer: 1, matrix: 1 };

fn info(codec: VideoCodec, sets: &[u8]) -> PictureInfo {
    *NalConfig::from_parameter_sets(codec, sets).unwrap().info()
}

#[test]
fn the_sequence_parameter_sets_of_nvenc_give_the_picture() {
    for (codec, sets) in [(VideoCodec::H264, H264_SETS), (VideoCodec::Hevc, HEVC_SETS)] {
        let info = info(codec, sets);
        assert_eq!((info.width, info.height, info.bit_depth), (2560, 1440, 8), "{codec:?}");
        assert_eq!((info.chroma, info.full_range), (Chroma::Yuv420, false), "{codec:?}");
        assert_eq!(info.color, Some(BT709), "{codec:?}: the VUI's colour description");
    }
}

#[test]
fn avcc_carries_profile_level_and_both_sets_and_reads_back() {
    let config = NalConfig::from_parameter_sets(VideoCodec::H264, H264_SETS).unwrap();
    let record = config.record();
    // Version 1, High profile (100), no constraint flags, level 5.2, four-byte lengths, one SPS.
    assert_eq!(&record[..6], &[1, 100, 0, 52, 0xFF, 0xE1]);
    // High profile: 4:2:0, 8-bit luma and chroma, no SPS extension.
    assert_eq!(&record[record.len() - 4..], &[0xFD, 0xF8, 0xF8, 0]);
    assert_eq!(config.parameter_sets(), H264_SETS, "the sets come back as the byte stream");
    assert_eq!(NalConfig::from_record(VideoCodec::H264, record).unwrap(), config);
}

#[test]
fn hvcc_carries_profile_tier_level_and_three_arrays_and_reads_back() {
    let config = NalConfig::from_parameter_sets(VideoCodec::Hevc, HEVC_SETS).unwrap();
    let record = config.record();
    // Version 1; profile space 0, high tier, Main (1); level 5.1 (153) after the compatibility
    // and constraint flags.
    assert_eq!(&record[..2], &[1, 0x21]);
    assert_eq!(record.get(12), Some(&153));
    // 4:2:0, 8-bit, one temporal layer, nested, four-byte lengths, three arrays.
    assert_eq!(&record[16..19], &[0xFD, 0xF8, 0xF8]);
    assert_eq!(&record[21..23], &[0x0F, 3]);
    assert_eq!(config.parameter_sets(), HEVC_SETS);
    assert_eq!(NalConfig::from_record(VideoCodec::Hevc, record).unwrap(), config);
}

#[test]
fn a_sample_holds_the_units_behind_lengths_without_sets() {
    // A keyframe as an encoder writes it: an access unit delimiter, the sets, then one slice
    // behind a three-byte start code, with a trailing zero byte.
    let slice = [0x65, 0x88, 0x84, 0x00, 0x10];
    let mut unit = vec![0, 0, 0, 1, 0x09, 0xF0];
    unit.extend_from_slice(H264_SETS);
    unit.extend_from_slice(&[0, 0, 1]);
    unit.extend_from_slice(&slice);
    unit.push(0);
    let sample = sample_of(VideoCodec::H264, &unit, &mut Units::default()).to_vec();
    assert_eq!(sample, [&[0, 0, 0, 5][..], &slice].concat());
    let units: Vec<&[u8]> = sample_units(&sample).map(Result::unwrap).collect();
    assert_eq!(units, [&slice[..]]);
}

/// Regression: the list of a frame's units grew inside the video thread for the first frame with
/// more of them than any before. It has a fixed length, and the sample holds the others too.
#[test]
fn a_sample_holds_every_unit_of_a_frame_with_more_than_are_listed() {
    for count in [1_u8, 15, 16, 17, 40] {
        let slices: Vec<_> = (0..count).map(|slice| vec![0x65, 0x88, slice, 0xFF]).collect();
        let mut frame = [&[0, 0, 0, 1, 0x09, 0xF0][..], H264_SETS].concat();
        let mut expected = Vec::new();
        for slice in &slices {
            frame.extend([&[0, 0, 0, 1][..], slice].concat());
            expected.extend([&[0, 0, 0, 4][..], slice].concat());
        }
        let mut units = Units::default();
        let sample = sample_of(VideoCodec::H264, &frame, &mut units);
        assert_eq!((sample.len(), sample.to_vec()), (expected.len(), expected), "{count} slices");
    }
}

/// The search asks 64 bytes at a time; a start code is found wherever it lies, and two zeros beside
/// each other are not one.
#[test]
fn a_start_code_is_found_at_every_place() {
    for len in [3, 63, 64, 65, 66, 67, 128, 131, 200] {
        for at in 0..=len - 3 {
            let mut data = vec![0xA5; len];
            data[at..at + 3].copy_from_slice(&START_CODE_PREFIX);
            assert_eq!(start_code(&data), Some(at), "{len} bytes");
            data[at + 2] = 2;
            assert_eq!(start_code(&data), None, "{len} bytes, two zeros at {at}");
        }
    }
    assert_eq!((start_code(&[]), start_code(&[0, 0])), (None, None));
}

#[test]
fn a_sample_whose_lengths_do_not_add_up_is_an_error() {
    for broken in [&[0, 0, 0, 9, 1, 2][..], &[0, 0, 1], &[0, 0, 0, 1, 7, 0, 0]] {
        assert!(sample_units(broken).any(|unit| unit.is_err()), "{broken:?}");
    }
}

#[test]
fn cut_and_garbage_parameter_sets_are_errors_not_panics() {
    for (codec, sets) in [(VideoCodec::H264, H264_SETS), (VideoCodec::Hevc, HEVC_SETS)] {
        let record = NalConfig::from_parameter_sets(codec, sets).unwrap().record().to_vec();
        for cut in 0..sets.len() {
            // A cut set either fails or, cut inside its last bytes, still reads.
            drop(NalConfig::from_parameter_sets(codec, &sets[..cut]));
        }
        for cut in 0..record.len() - 1 {
            drop(NalConfig::from_record(codec, &record[..cut]));
        }
        assert!(NalConfig::from_parameter_sets(codec, &sets[..8]).is_err(), "{codec:?}");
        assert!(NalConfig::from_record(codec, &record[..10]).is_err(), "{codec:?}");
        let noise: Vec<u8> = (0..200_u32).map(|i| (i * 37 % 251) as u8).collect();
        drop(NalConfig::from_record(codec, &noise));
        drop(NalConfig::from_parameter_sets(codec, &[&[0, 0, 0, 1][..], &noise].concat()));
    }
    assert!(NalConfig::from_parameter_sets(VideoCodec::Av1, H264_SETS).is_err());
}
