//! The sequence parameter sets of H.264 (ITU-T H.264, 7.3.2.1.1 and E.1.1) and HEVC (ITU-T
//! H.265, 7.3.2.2, 7.3.3 and E.2.1), read as far as the container needs them: the picture size
//! after cropping, the bit depth, the chroma layout and the colour description of the VUI, plus
//! the profile and level bytes that `avcC` and `hvcC` repeat.
//!
//! Written from the two recommendations and checked against ffprobe on NVENC's own parameter
//! sets (the fixtures of the tests). The colour description of an HEVC set sits behind the
//! short-term reference picture sets; a set whose tail does not read (scaling list data, which
//! NVENC does not write) keeps its size and bit depth and names no colours.

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use crate::codec::PictureInfo;
use crate::codec::av1::{Chroma, ColorDescription};
use crate::error::{MediaError, Result};

/// The largest count a loop here runs for: the recommendations' own bounds are far below it,
/// and a hostile set cannot ask for more.
const MAX_COUNT: u32 = 256;

/// What a sequence parameter set says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Sps {
    pub info: PictureInfo,
    pub chroma_format_idc: u8,
    pub bit_depth_chroma: u8,
    /// H.264: `profile_idc`, the constraint flags and `level_idc`. HEVC: the twelve bytes of
    /// the general profile, tier and level.
    pub profile: Vec<u8>,
    /// HEVC: `sps_max_sub_layers_minus1` and `sps_temporal_id_nesting_flag`.
    pub sub_layers: (u8, bool),
}

/// The payload of a NAL unit without its emulation prevention bytes (`00 00 03` reads `00 00`).
fn rbsp(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len());
    let mut zeros = 0;
    for &byte in payload {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

/// MSB-first bit reader with the Exp-Golomb codes of both recommendations (9.1 and 9.2).
struct Bits<'a> {
    data: &'a [u8],
    bit: usize,
}

impl Bits<'_> {
    fn flag(&mut self) -> Result<bool> {
        let byte = *self.data.get(self.bit / 8).ok_or(MediaError::Truncated("parameter set"))?;
        let value = (byte >> (7 - self.bit % 8)) & 1;
        self.bit += 1;
        Ok(value == 1)
    }

    fn bits(&mut self, n: u32) -> Result<u32> {
        let mut value: u32 = 0;
        for _ in 0..n.min(32) {
            value = (value << 1) | u32::from(self.flag()?);
        }
        Ok(value)
    }

    fn skip(&mut self, n: usize) -> Result<()> {
        self.bit = self.bit.checked_add(n).ok_or(MediaError::Truncated("parameter set"))?;
        if self.bit > self.data.len() * 8 {
            return Err(MediaError::Truncated("parameter set"));
        }
        Ok(())
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(u8::try_from(self.bits(8)?).unwrap_or(u8::MAX))
    }

    /// `ue(v)`.
    fn ue(&mut self) -> Result<u32> {
        let mut leading_zeros = 0;
        while !self.flag()? {
            leading_zeros += 1;
            if leading_zeros >= 32 {
                return Err(MediaError::Malformed("Exp-Golomb code"));
            }
        }
        let value = self.bits(leading_zeros)?;
        Ok(value.saturating_add((1 << leading_zeros) - 1))
    }

    /// `se(v)`.
    fn se(&mut self) -> Result<i64> {
        let code = i64::from(self.ue()?);
        Ok(if code % 2 == 0 { -(code / 2) } else { (code + 1) / 2 })
    }

    /// `ue(v)` as a loop count.
    fn count(&mut self) -> Result<u32> {
        let count = self.ue()?;
        if count > MAX_COUNT {
            return Err(MediaError::Malformed("parameter set count"));
        }
        Ok(count)
    }
}

fn chroma(format_idc: u32) -> Result<Chroma> {
    match format_idc {
        0 => Ok(Chroma::Mono),
        1 => Ok(Chroma::Yuv420),
        2 => Ok(Chroma::Yuv422),
        3 => Ok(Chroma::Yuv444),
        _ => Err(MediaError::Malformed("chroma_format_idc")),
    }
}

/// The samples one cropping unit stands for, across and down.
fn crop_units(chroma: Chroma) -> (u32, u32) {
    match chroma {
        Chroma::Yuv420 => (2, 2),
        Chroma::Yuv422 => (2, 1),
        Chroma::Mono | Chroma::Yuv444 => (1, 1),
    }
}

fn depth(minus8: u32) -> Result<u8> {
    match minus8 {
        0..=8 => Ok(u8::try_from(minus8 + 8).unwrap_or(8)),
        _ => Err(MediaError::Malformed("bit depth")),
    }
}

fn cropped(coded: u32, unit: u32, before: u32, after: u32) -> Result<u32> {
    let cut = before.checked_add(after).and_then(|sum| sum.checked_mul(unit));
    cut.and_then(|cut| coded.checked_sub(cut))
        .filter(|size| *size > 0)
        .ok_or(MediaError::Malformed("picture cropping"))
}

/// The start of `vui_parameters()`, the same in both recommendations: the colour description
/// and the range.
fn vui_colours(b: &mut Bits<'_>) -> Result<(Option<ColorDescription>, bool)> {
    if b.flag()? && b.byte()? == 255 {
        b.skip(32)?; // sar_width, sar_height
    }
    if b.flag()? {
        b.flag()?; // overscan_appropriate_flag
    }
    if !b.flag()? {
        return Ok((None, false));
    }
    b.bits(3)?; // video_format
    let full_range = b.flag()?;
    let description = if b.flag()? {
        Some(ColorDescription { primaries: b.byte()?, transfer: b.byte()?, matrix: b.byte()? })
    } else {
        None
    };
    Ok((description, full_range))
}

/// `scaling_list()` of H.264 (7.3.2.1.1.1), read over.
fn skip_h264_scaling_list(b: &mut Bits<'_>, size: u32) -> Result<()> {
    let (mut last, mut next) = (8_i64, 8_i64);
    for _ in 0..size {
        if next != 0 {
            next = (last + b.se()? + 256).rem_euclid(256);
        }
        if next != 0 {
            last = next;
        }
    }
    Ok(())
}

/// An H.264 sequence parameter set, NAL header included.
pub(super) fn h264(nal: &[u8]) -> Result<Sps> {
    let data = rbsp(nal.get(1..).ok_or(MediaError::Truncated("SPS"))?);
    let profile = data.get(..3).ok_or(MediaError::Truncated("SPS"))?.to_vec();
    let profile_idc = profile.first().copied().unwrap_or(0);
    let mut b = Bits { data: &data, bit: 24 };
    b.ue()?; // seq_parameter_set_id
    let (mut format_idc, mut luma, mut chroma_depth) = (1, 8, 8);
    if matches!(
        profile_idc,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        format_idc = b.ue()?;
        if format_idc == 3 {
            b.flag()?; // separate_colour_plane_flag
        }
        luma = depth(b.ue()?)?;
        chroma_depth = depth(b.ue()?)?;
        b.flag()?; // qpprime_y_zero_transform_bypass_flag
        if b.flag()? {
            for list in 0..if format_idc == 3 { 12 } else { 8 } {
                if b.flag()? {
                    skip_h264_scaling_list(&mut b, if list < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    let chroma = chroma(format_idc)?;
    b.ue()?; // log2_max_frame_num_minus4
    match b.ue()? {
        0 => {
            b.ue()?; // log2_max_pic_order_cnt_lsb_minus4
        }
        1 => {
            b.flag()?; // delta_pic_order_always_zero_flag
            b.se()?; // offset_for_non_ref_pic
            b.se()?; // offset_for_top_to_bottom_field
            for _ in 0..b.count()? {
                b.se()?; // offset_for_ref_frame
            }
        }
        _ => {}
    }
    b.ue()?; // max_num_ref_frames
    b.flag()?; // gaps_in_frame_num_value_allowed_flag
    let width_mbs = b.ue()?.saturating_add(1);
    let height_units = b.ue()?.saturating_add(1);
    let frame_mbs_only = b.flag()?;
    if !frame_mbs_only {
        b.flag()?; // mb_adaptive_frame_field_flag
    }
    b.flag()?; // direct_8x8_inference_flag
    let crop = if b.flag()? { [b.ue()?, b.ue()?, b.ue()?, b.ue()?] } else { [0; 4] };
    let fields = if frame_mbs_only { 1 } else { 2 };
    let (unit_x, unit_y) = crop_units(chroma);
    let coded_width = width_mbs.checked_mul(16).ok_or(MediaError::Malformed("SPS width"))?;
    let coded_height =
        height_units.checked_mul(16 * fields).ok_or(MediaError::Malformed("SPS height"))?;
    let [left, right, top, bottom] = crop;
    let width = cropped(coded_width, unit_x, left, right)?;
    let height = cropped(coded_height, unit_y * fields, top, bottom)?;
    let (color, full_range) = if b.flag()? { vui_colours(&mut b)? } else { (None, false) };
    Ok(Sps {
        info: PictureInfo { width, height, bit_depth: luma, chroma, color, full_range },
        chroma_format_idc: u8::try_from(format_idc).unwrap_or(1),
        bit_depth_chroma: chroma_depth,
        profile,
        sub_layers: (0, false),
    })
}

/// An HEVC sequence parameter set, NAL header included.
pub(super) fn hevc(nal: &[u8]) -> Result<Sps> {
    let data = rbsp(nal.get(2..).ok_or(MediaError::Truncated("SPS"))?);
    let mut b = Bits { data: &data, bit: 0 };
    b.bits(4)?; // sps_video_parameter_set_id
    let sub_layers = u8::try_from(b.bits(3)?).unwrap_or(0);
    let nesting = b.flag()?;
    // general_profile_space to general_level_idc: 96 bits, byte aligned here.
    let profile = data.get(1..13).ok_or(MediaError::Truncated("SPS"))?.to_vec();
    b.skip(96)?;
    let mut present = [(false, false); 8];
    for layer in present.iter_mut().take(usize::from(sub_layers)) {
        *layer = (b.flag()?, b.flag()?);
    }
    if sub_layers > 0 {
        b.skip(2 * (8 - usize::from(sub_layers)))?;
    }
    for (profile_present, level_present) in present {
        b.skip(if profile_present { 88 } else { 0 } + if level_present { 8 } else { 0 })?;
    }
    b.ue()?; // sps_seq_parameter_set_id
    let format_idc = b.ue()?;
    if format_idc == 3 {
        b.flag()?; // separate_colour_plane_flag
    }
    let chroma = chroma(format_idc)?;
    let coded_width = b.ue()?;
    let coded_height = b.ue()?;
    let crop = if b.flag()? { [b.ue()?, b.ue()?, b.ue()?, b.ue()?] } else { [0; 4] };
    let (unit_x, unit_y) = crop_units(chroma);
    let [left, right, top, bottom] = crop;
    let width = cropped(coded_width, unit_x, left, right)?;
    let height = cropped(coded_height, unit_y, top, bottom)?;
    let luma = depth(b.ue()?)?;
    let chroma_depth = depth(b.ue()?)?;
    let poc_bits = b.ue()?.saturating_add(4);
    let (color, full_range) = hevc_tail(&mut b, sub_layers, poc_bits).unwrap_or((None, false));
    Ok(Sps {
        info: PictureInfo { width, height, bit_depth: luma, chroma, color, full_range },
        chroma_format_idc: u8::try_from(format_idc).unwrap_or(1),
        bit_depth_chroma: chroma_depth,
        profile,
        sub_layers: (sub_layers, nesting),
    })
}

/// From `sps_sub_layer_ordering_info_present_flag` to the colour description of the VUI.
fn hevc_tail(
    b: &mut Bits<'_>,
    sub_layers: u8,
    poc_bits: u32,
) -> Result<(Option<ColorDescription>, bool)> {
    let first = if b.flag()? { 0 } else { sub_layers };
    for _ in first..=sub_layers {
        b.ue()?; // sps_max_dec_pic_buffering_minus1
        b.ue()?; // sps_max_num_reorder_pics
        b.ue()?; // sps_max_latency_increase_plus1
    }
    for _ in 0..6 {
        b.ue()?; // coding block and transform block sizes, transform hierarchy depths
    }
    if b.flag()? && b.flag()? {
        return Err(MediaError::Unsupported("HEVC scaling list data"));
    }
    b.skip(2)?; // amp_enabled_flag, sample_adaptive_offset_enabled_flag
    if b.flag()? {
        b.skip(8)?; // pcm sample bit depths
        b.ue()?;
        b.ue()?;
        b.flag()?; // pcm_loop_filter_disabled_flag
    }
    let sets = b.count()?;
    let mut previous = 0;
    for index in 0..sets {
        previous = short_term_ref_pic_set(b, index, previous)?;
    }
    if b.flag()? {
        for _ in 0..b.count()? {
            b.bits(poc_bits)?; // lt_ref_pic_poc_lsb_sps
            b.flag()?; // used_by_curr_pic_lt_sps_flag
        }
    }
    b.skip(2)?; // sps_temporal_mvp_enabled_flag, strong_intra_smoothing_enabled_flag
    if b.flag()? { vui_colours(b) } else { Ok((None, false)) }
}

/// `st_ref_pic_set(index)` (7.3.7) in a sequence parameter set; returns its `NumDeltaPocs`,
/// which the next set's prediction needs (`previous` is that of set `index - 1`).
fn short_term_ref_pic_set(b: &mut Bits<'_>, index: u32, previous: u32) -> Result<u32> {
    if index > 0 && b.flag()? {
        b.flag()?; // delta_rps_sign
        b.ue()?; // abs_delta_rps_minus1
        let mut count = 0;
        for _ in 0..=previous {
            let used = b.flag()?;
            if used || b.flag()? {
                count += 1;
            }
        }
        return Ok(count);
    }
    let negative = b.count()?;
    let positive = b.count()?;
    for _ in 0..negative + positive {
        b.ue()?; // delta_poc_s0_minus1 or delta_poc_s1_minus1
        b.flag()?; // used_by_curr_pic_s0_flag or used_by_curr_pic_s1_flag
    }
    Ok(negative + positive)
}
