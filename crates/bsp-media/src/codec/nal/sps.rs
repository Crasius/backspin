//! What the sequence parameter sets of H.264 (`super::h264`) and HEVC (`super::hevc`) share: the
//! chroma layout, the bit depth, the size after cropping and the start of the VUI, the same in both
//! recommendations (ITU-T H.264 E.1.1, H.265 E.2.1).
//!
//! Written from the two recommendations and checked against ffprobe on NVENC's own parameter sets
//! (the fixtures of the tests).

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use crate::codec::av1::{Chroma, ColorDescription};
use crate::codec::bits::Bits;
use crate::error::{MediaError, Result};

pub(super) fn chroma_of(format_idc: u8) -> Result<Chroma> {
    match format_idc {
        0 => Ok(Chroma::Mono),
        1 => Ok(Chroma::Yuv420),
        2 => Ok(Chroma::Yuv422),
        3 => Ok(Chroma::Yuv444),
        _ => Err(MediaError::Malformed("chroma_format_idc")),
    }
}

/// The samples one cropping unit stands for, across and down.
pub(super) fn crop_units(chroma: Chroma) -> (u32, u32) {
    match chroma {
        Chroma::Yuv420 => (2, 2),
        Chroma::Yuv422 => (2, 1),
        Chroma::Mono | Chroma::Yuv444 => (1, 1),
    }
}

/// The first shown sample of a picture cropped by `left` and `top` units.
pub(super) fn origin(chroma: Chroma, fields: u32, left: u32, top: u32) -> (u32, u32) {
    let (x, y) = crop_units(chroma);
    (left.saturating_mul(x), top.saturating_mul(y * fields))
}

pub(super) fn depth_of(minus8: u32) -> Result<u8> {
    match minus8 {
        0..=8 => Ok(u8::try_from(minus8 + 8).unwrap_or(8)),
        _ => Err(MediaError::Malformed("bit depth")),
    }
}

pub(super) fn cropped(coded: u32, unit: u32, before: u32, after: u32) -> Result<u32> {
    let cut = before.checked_add(after).and_then(|sum| sum.checked_mul(unit));
    cut.and_then(|cut| coded.checked_sub(cut))
        .filter(|size| *size > 0)
        .ok_or(MediaError::Malformed("picture cropping"))
}

/// The start of `vui_parameters()`: the colour description and the range.
pub(super) fn vui_colours(b: &mut Bits<'_>) -> Result<(Option<ColorDescription>, bool)> {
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
