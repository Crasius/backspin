//! A small walker over the NAL units of an H.264 or HEVC byte stream (Annex B of both
//! standards), the format NVENC writes for these codecs: each unit follows a start code of
//! three or four bytes (`00 00 01`, `00 00 00 01`). It reads only what the encoder's tests and
//! the encoder itself need: the unit types, whether an access unit carries its parameter sets
//! and an IDR picture, and the level (and HEVC tier) a sequence parameter set names, which the
//! encoder keeps for its session as it keeps AV1's (`crate::obu`).
//!
//! The input is NVENC output, so it is data from outside the process (RS-DONT-04): every read is
//! checked and a stream without what is asked for is a `NalError`, never a panic.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use bsp_model::clip::VideoCodec;

/// H.264 `nal_unit_type` values (Rec. ITU-T H.264, table 7-1).
pub const H264_IDR: u8 = 5;
pub const H264_SPS: u8 = 7;
pub const H264_PPS: u8 = 8;
/// HEVC `nal_unit_type` values (Rec. ITU-T H.265, table 7-1).
pub const HEVC_IDR_W_RADL: u8 = 19;
pub const HEVC_IDR_N_LP: u8 = 20;
pub const HEVC_VPS: u8 = 32;
pub const HEVC_SPS: u8 = 33;
pub const HEVC_PPS: u8 = 34;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NalError {
    #[error("the data holds no sequence parameter set")]
    NoSequenceParameterSet,
    #[error("the sequence parameter set ends before its level")]
    Truncated,
    #[error("AV1 has no NAL units")]
    NotNalCodec,
}

/// One NAL unit of a byte stream: its type and its bytes without the start code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nal<'a> {
    pub kind: u8,
    pub bytes: &'a [u8],
}

/// The NAL units of `data` in order, for `codec`'s header layout. Bytes before the first start
/// code are skipped; a unit's trailing zero bytes (before a four-byte start code) are dropped.
pub fn nals(codec: VideoCodec, data: &[u8]) -> Nals<'_> {
    Nals { codec, rest: after_start_code(data) }
}

#[derive(Clone, Debug)]
pub struct Nals<'a> {
    codec: VideoCodec,
    /// What follows the last start code found, `None` once the data is used up.
    rest: Option<&'a [u8]>,
}

impl<'a> Iterator for Nals<'a> {
    type Item = Nal<'a>;

    fn next(&mut self) -> Option<Nal<'a>> {
        loop {
            let rest = self.rest?;
            let (unit, next) = match start_code(rest) {
                Some((at, len)) => (rest.get(..at)?, rest.get(at + len..)),
                None => (rest, None),
            };
            self.rest = next;
            let unit = unit.strip_suffix(&[0]).unwrap_or(unit);
            if let Some(&first) = unit.first() {
                let kind = match self.codec {
                    VideoCodec::Hevc => (first >> 1) & 0x3f,
                    VideoCodec::H264 | VideoCodec::Av1 => first & 0x1f,
                };
                return Some(Nal { kind, bytes: unit });
            }
        }
    }
}

/// The offset and length of the first `00 00 01` in `data`.
fn start_code(data: &[u8]) -> Option<(usize, usize)> {
    data.windows(3).position(|w| w == [0, 0, 1]).map(|at| (at, 3))
}

fn after_start_code(data: &[u8]) -> Option<&[u8]> {
    let (at, len) = start_code(data)?;
    data.get(at + len..)
}

/// What an access unit (one encoded packet) holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AccessUnit {
    /// The sequence and picture parameter sets (and HEVC's video parameter set) are all there.
    pub parameter_sets: bool,
    pub idr: bool,
    /// Coded slices of the picture.
    pub slices: u32,
}

impl AccessUnit {
    /// A decoder can start here: the unit carries its parameter sets and an IDR picture.
    pub fn is_random_access_point(self) -> bool {
        self.parameter_sets && self.idr
    }
}

/// Inspects one access unit of `codec`.
pub fn inspect(codec: VideoCodec, data: &[u8]) -> AccessUnit {
    let mut unit = AccessUnit::default();
    let (mut vps, mut sps, mut pps) = (codec != VideoCodec::Hevc, false, false);
    for nal in nals(codec, data) {
        match (codec, nal.kind) {
            (VideoCodec::Hevc, HEVC_VPS) => vps = true,
            (VideoCodec::Hevc, HEVC_SPS) | (VideoCodec::H264, H264_SPS) => sps = true,
            (VideoCodec::Hevc, HEVC_PPS) | (VideoCodec::H264, H264_PPS) => pps = true,
            (VideoCodec::Hevc, HEVC_IDR_W_RADL | HEVC_IDR_N_LP) | (VideoCodec::H264, H264_IDR) => {
                unit.idr = true;
                unit.slices += 1;
            }
            // H.264 slices are types 1 to 5, HEVC's 0 to 21 (reserved ones included).
            (VideoCodec::H264, 1..=4) | (VideoCodec::Hevc, 0..=21) => unit.slices += 1,
            _ => {}
        }
    }
    unit.parameter_sets = vps && sps && pps;
    unit
}

/// The parameter sets of `data`, each with a four-byte start code, in stream order: what
/// `nvEncGetSequenceParams` returns and what a keyframe repeats in band.
pub fn parameter_sets(codec: VideoCodec, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for nal in nals(codec, data) {
        let is_set = match codec {
            VideoCodec::H264 => matches!(nal.kind, H264_SPS | H264_PPS),
            VideoCodec::Hevc => matches!(nal.kind, HEVC_VPS | HEVC_SPS | HEVC_PPS),
            VideoCodec::Av1 => false,
        };
        if is_set {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(nal.bytes);
        }
    }
    out
}

/// The level and tier the first sequence parameter set of `data` names, as NVENC's config
/// takes them: H.264's `level_idc` (41 is level 4.1) with tier 0; HEVC's `general_level_idc`
/// (153 is level 5.1) and `general_tier_flag`.
pub fn level_and_tier(codec: VideoCodec, data: &[u8]) -> Result<(u32, u32), NalError> {
    let sps_kind = match codec {
        VideoCodec::H264 => H264_SPS,
        VideoCodec::Hevc => HEVC_SPS,
        VideoCodec::Av1 => return Err(NalError::NotNalCodec),
    };
    let sps = nals(codec, data)
        .find(|nal| nal.kind == sps_kind)
        .ok_or(NalError::NoSequenceParameterSet)?;
    let mut payload = Rbsp { bytes: sps.bytes, at: 0, zeros: 0 };
    let mut byte = |skip: usize| -> Result<u8, NalError> {
        for _ in 0..skip {
            payload.next().ok_or(NalError::Truncated)?;
        }
        payload.next().ok_or(NalError::Truncated)
    };
    if codec == VideoCodec::H264 {
        // nal header (1), profile_idc (1), constraint flags (1), level_idc.
        return Ok((u32::from(byte(3)?), 0));
    }
    // nal header (2), sps_video_parameter_set_id u(4) sps_max_sub_layers_minus1 u(3)
    // sps_temporal_id_nesting_flag u(1), then profile_tier_level: general_profile_space u(2)
    // general_tier_flag u(1) general_profile_idc u(5).
    let tier = (byte(3)? >> 5) & 1;
    // general_profile_compatibility_flag[32] (4 bytes), the source and constraint flags
    // (6 bytes), general_level_idc.
    let level = byte(10)?;
    Ok((u32::from(level), u32::from(tier)))
}

/// A NAL unit's bytes without its emulation prevention bytes (`00 00 03` reads `00 00`).
struct Rbsp<'a> {
    bytes: &'a [u8],
    at: usize,
    zeros: u8,
}

impl Iterator for Rbsp<'_> {
    type Item = u8;

    fn next(&mut self) -> Option<u8> {
        let mut byte = *self.bytes.get(self.at)?;
        self.at += 1;
        if self.zeros >= 2 && byte == 3 {
            self.zeros = 0;
            byte = *self.bytes.get(self.at)?;
            self.at += 1;
        }
        self.zeros = if byte == 0 { self.zeros.saturating_add(1) } else { 0 };
        Some(byte)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NVENC's own parameter sets \[measured on an RTX 5090, driver 32.0.16.2101\]:
    /// 2560 x 1440 at 144 fps and 100 Mbit/s, as `nvEncGetSequenceParams` returned them.
    const H264_SETS: &[u8] = include_bytes!("../tests/fixtures/h264_1440p144_sets.bin");
    const HEVC_SETS: &[u8] = include_bytes!("../tests/fixtures/hevc_1440p144_sets.bin");

    #[test]
    fn the_units_of_a_byte_stream_come_out_with_their_types() {
        // Three- and four-byte start codes, a trailing zero and bytes before the first code.
        let stream = [0xff, 0, 0, 0, 1, 0x67, 0x64, 0, 0, 1, 0x68, 0xee, 0, 0, 0, 1, 0x65, 0x88];
        let units: Vec<_> = nals(VideoCodec::H264, &stream).collect();
        let kinds: Vec<u8> = units.iter().map(|nal| nal.kind).collect();
        assert_eq!(kinds, [H264_SPS, H264_PPS, H264_IDR]);
        assert_eq!(units[0].bytes, [0x67, 0x64]);
        assert_eq!(units[1].bytes, [0x68, 0xee]);
        assert_eq!(units[2].bytes, [0x65, 0x88]);
        assert_eq!(nals(VideoCodec::H264, &[1, 2, 3]).count(), 0);
        assert_eq!(nals(VideoCodec::H264, &[0, 0, 1]).count(), 0);
        // HEVC's type sits in bits 1 to 6 of the first header byte.
        let hevc =
            [0, 0, 0, 1, 0x40, 1, 0, 0, 0, 1, 0x42, 1, 0, 0, 0, 1, 0x44, 1, 0, 0, 1, 0x26, 1];
        let kinds: Vec<u8> = nals(VideoCodec::Hevc, &hevc).map(|nal| nal.kind).collect();
        assert_eq!(kinds, [HEVC_VPS, HEVC_SPS, HEVC_PPS, HEVC_IDR_W_RADL]);
    }

    #[test]
    fn an_idr_unit_with_its_parameter_sets_is_a_random_access_point() {
        let key = [0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 1, 0, 0, 0, 1, 0x65, 1];
        let unit = inspect(VideoCodec::H264, &key);
        assert_eq!(unit, AccessUnit { parameter_sets: true, idr: true, slices: 1 });
        assert!(unit.is_random_access_point());
        let delta = inspect(VideoCodec::H264, &[0, 0, 0, 1, 0x41, 1]);
        assert_eq!(delta, AccessUnit { parameter_sets: false, idr: false, slices: 1 });
        // An IDR picture without its parameter sets is no place to start decoding.
        assert!(!inspect(VideoCodec::H264, &[0, 0, 0, 1, 0x65, 1]).is_random_access_point());
        // HEVC needs its video parameter set too.
        let no_vps = [0, 0, 0, 1, 0x42, 1, 0, 0, 0, 1, 0x44, 1, 0, 0, 1, 0x26, 1];
        assert!(!inspect(VideoCodec::Hevc, &no_vps).is_random_access_point());
        let hevc_delta = inspect(VideoCodec::Hevc, &[0, 0, 0, 1, 0x02, 1]);
        assert_eq!(hevc_delta, AccessUnit { parameter_sets: false, idr: false, slices: 1 });
    }

    #[test]
    fn the_level_of_nvencs_parameter_sets_is_read() {
        // H.264 level 5.2; HEVC level 5.1 (153), high tier.
        assert_eq!(level_and_tier(VideoCodec::H264, H264_SETS), Ok((52, 0)));
        assert_eq!(level_and_tier(VideoCodec::Hevc, HEVC_SETS), Ok((153, 1)));
        assert_eq!(parameter_sets(VideoCodec::H264, H264_SETS), H264_SETS);
        assert_eq!(parameter_sets(VideoCodec::Hevc, HEVC_SETS), HEVC_SETS);
        assert_eq!(inspect(VideoCodec::Hevc, HEVC_SETS).slices, 0);
    }

    #[test]
    fn emulation_prevention_bytes_do_not_shift_the_level() {
        // An HEVC SPS whose constraint flags hold `00 00 03 00`: the level follows them.
        let sps = [
            0, 0, 0, 1, 0x42, 0x01, 0x01, 0x21, 0x60, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00,
            0x03, 0x00, 0x00, 0x03, 0x00, 0x99,
        ];
        assert_eq!(level_and_tier(VideoCodec::Hevc, &sps), Ok((0x99, 1)));
        // H.264: header, profile 100, flags 0, level 42.
        let avc = [0, 0, 0, 1, 0x67, 0x64, 0x00, 0x2a, 0xac];
        assert_eq!(level_and_tier(VideoCodec::H264, &avc), Ok((42, 0)));
    }

    #[test]
    fn a_stream_without_a_whole_sequence_parameter_set_names_no_level() {
        let pps_only = [0, 0, 0, 1, 0x68, 1];
        assert_eq!(
            level_and_tier(VideoCodec::H264, &pps_only),
            Err(NalError::NoSequenceParameterSet)
        );
        assert_eq!(
            level_and_tier(VideoCodec::H264, &[0, 0, 0, 1, 0x67, 0x64]),
            Err(NalError::Truncated)
        );
        assert_eq!(
            level_and_tier(VideoCodec::Hevc, &[0, 0, 0, 1, 0x42, 1, 1, 0x21]),
            Err(NalError::Truncated)
        );
        assert_eq!(level_and_tier(VideoCodec::Av1, H264_SETS), Err(NalError::NotNalCodec));
    }
}
