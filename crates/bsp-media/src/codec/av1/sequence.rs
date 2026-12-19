//! The AV1 sequence header (AV1 spec 5.5) up to the end of `color_config()`: the fields that
//! fill the `av1C` record and the `av01` sample entry, and the colour description the
//! thumbnail converter needs.
//!
//! Written from the spec and checked field by field against rav1d's `parse_seq_hdr`
//! (`rav1d-1.1.0/src/obu.rs`) while rav1d was the crate's decoder; it left with every CPU video
//! decoder, and the tests check the header against the fixture stream's known format.

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use crate::error::{MediaError, Result};

/// Chroma layout of the coded pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chroma {
    Mono,
    Yuv420,
    Yuv422,
    Yuv444,
}

/// `color_description` of the sequence header (ITU-T H.273 code points).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorDescription {
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
}

/// The sequence header fields the container and the thumbnail converter use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SequenceInfo {
    pub profile: u8,
    /// `seq_level_idx[0]`.
    pub level: u8,
    /// `seq_tier[0]`.
    pub tier: u8,
    pub bit_depth: u8,
    pub chroma: Chroma,
    pub chroma_sample_position: u8,
    pub max_width: u32,
    pub max_height: u32,
    pub color: Option<ColorDescription>,
    pub full_range: bool,
    pub reduced_still_picture_header: bool,
}

/// Parses `sequence_header_obu()` (AV1 spec 5.5) up to the end of `color_config()`.
pub(super) fn parse_sequence_header(payload: &[u8]) -> Result<SequenceInfo> {
    let mut b = BitReader::new(payload);
    let profile = u8::try_from(b.bits(3)?).unwrap_or(u8::MAX);
    if profile > 2 {
        return Err(MediaError::Unsupported("AV1 profile"));
    }
    let _still_picture = b.bit()?;
    let reduced_still_picture_header = b.bit()?;
    let (level, tier) =
        if reduced_still_picture_header { (b.bits(5)?, 0) } else { operating_points(&mut b)? };
    let width_bits = b.bits(4)? + 1;
    let height_bits = b.bits(4)? + 1;
    let max_width = b.bits(width_bits)? + 1;
    let max_height = b.bits(height_bits)? + 1;
    if !reduced_still_picture_header && b.bit()? {
        b.bits(4)?; // delta_frame_id_length_minus_2
        b.bits(3)?; // additional_frame_id_length_minus_1
    }
    b.bits(3)?; // use_128x128_superblock, enable_filter_intra, enable_intra_edge_filter
    if !reduced_still_picture_header {
        b.bits(4)?; // interintra, masked compound, warped motion, dual filter
        let order_hint = b.bit()?;
        if order_hint {
            b.bits(2)?; // enable_jnt_comp, enable_ref_frame_mvs
        }
        let choose_screen_content_tools = b.bit()?;
        let screen_content_tools = choose_screen_content_tools || b.bit()?;
        if screen_content_tools && !b.bit()? {
            b.bit()?; // seq_force_integer_mv
        }
        if order_hint {
            b.bits(3)?; // order_hint_bits_minus_1
        }
    }
    b.bits(3)?; // enable_superres, enable_cdef, enable_restoration
    let color = color_config(&mut b, profile)?;
    Ok(SequenceInfo {
        profile,
        level: u8::try_from(level).unwrap_or(u8::MAX),
        tier: u8::try_from(tier).unwrap_or(0),
        bit_depth: color.bit_depth,
        chroma: color.chroma,
        chroma_sample_position: color.chroma_sample_position,
        max_width,
        max_height,
        color: color.description,
        full_range: color.full_range,
        reduced_still_picture_header,
    })
}

/// Timing, decoder model and operating points; returns `seq_level_idx[0]` and `seq_tier[0]`.
fn operating_points(b: &mut BitReader<'_>) -> Result<(u32, u32)> {
    let mut decoder_model_info_present = false;
    let mut buffer_delay_length = 0;
    if b.bit()? {
        // timing_info()
        b.bits(32)?; // num_units_in_display_tick
        b.bits(32)?; // time_scale
        if b.bit()? {
            b.uvlc()?; // num_ticks_per_picture_minus_1
        }
        decoder_model_info_present = b.bit()?;
        if decoder_model_info_present {
            buffer_delay_length = b.bits(5)? + 1;
            b.bits(32)?; // num_units_in_decoding_tick
            b.bits(10)?; // buffer_removal_time_length_minus_1, frame_presentation_time_length_minus_1
        }
    }
    let initial_display_delay_present = b.bit()?;
    let count = b.bits(5)? + 1;
    let mut first = None;
    for _ in 0..count {
        b.bits(12)?; // operating_point_idc
        let level = b.bits(5)?;
        let tier = if level > 7 { b.bits(1)? } else { 0 };
        if decoder_model_info_present && b.bit()? {
            b.bits(buffer_delay_length)?; // decoder_buffer_delay
            b.bits(buffer_delay_length)?; // encoder_buffer_delay
            b.bit()?; // low_delay_mode_flag
        }
        if initial_display_delay_present && b.bit()? {
            b.bits(4)?;
        }
        first.get_or_insert((level, tier));
    }
    first.ok_or(MediaError::Malformed("AV1 operating points"))
}

struct ColorConfig {
    bit_depth: u8,
    chroma: Chroma,
    chroma_sample_position: u8,
    description: Option<ColorDescription>,
    full_range: bool,
}

/// `color_config()` (AV1 spec 5.5.2).
fn color_config(b: &mut BitReader<'_>, profile: u8) -> Result<ColorConfig> {
    let high_bitdepth = b.bit()?;
    let twelve_bit = profile == 2 && high_bitdepth && b.bit()?;
    let bit_depth = if twelve_bit {
        12
    } else if high_bitdepth {
        10
    } else {
        8
    };
    let mono = profile != 1 && b.bit()?;
    let description = if b.bit()? {
        let primaries = u8::try_from(b.bits(8)?).unwrap_or(2);
        let transfer = u8::try_from(b.bits(8)?).unwrap_or(2);
        let matrix = u8::try_from(b.bits(8)?).unwrap_or(2);
        Some(ColorDescription { primaries, transfer, matrix })
    } else {
        None
    };
    let mut config = ColorConfig {
        bit_depth,
        chroma: Chroma::Yuv420,
        chroma_sample_position: 0,
        description,
        full_range: false,
    };
    if mono {
        config.full_range = b.bit()?;
        config.chroma = Chroma::Mono;
        return Ok(config);
    }
    // BT.709 primaries, sRGB transfer and the identity matrix: 4:4:4 RGB, full range.
    if description.is_some_and(|d| d.primaries == 1 && d.transfer == 13 && d.matrix == 0) {
        config.full_range = true;
        config.chroma = Chroma::Yuv444;
    } else {
        config.full_range = b.bit()?;
        let (ss_x, ss_y) = match profile {
            0 => (true, true),
            1 => (false, false),
            _ if bit_depth == 12 => {
                let ss_x = b.bit()?;
                (ss_x, ss_x && b.bit()?)
            }
            _ => (true, false),
        };
        config.chroma = match (ss_x, ss_y) {
            (true, true) => Chroma::Yuv420,
            (true, false) => Chroma::Yuv422,
            _ => Chroma::Yuv444,
        };
        if ss_x && ss_y {
            config.chroma_sample_position = u8::try_from(b.bits(2)?).unwrap_or(0);
        }
    }
    b.bit()?; // separate_uv_delta_q
    Ok(config)
}

/// MSB-first bit reader over an OBU payload.
pub(super) struct BitReader<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> BitReader<'a> {
    pub(super) fn new(data: &'a [u8]) -> Self {
        Self { data, bit: 0 }
    }

    pub(super) fn bit(&mut self) -> Result<bool> {
        let byte = *self.data.get(self.bit / 8).ok_or(MediaError::Truncated("AV1 header"))?;
        let value = (byte >> (7 - self.bit % 8)) & 1;
        self.bit += 1;
        Ok(value == 1)
    }

    /// `f(n)` for `n` up to 32.
    pub(super) fn bits(&mut self, n: u32) -> Result<u32> {
        let mut value: u32 = 0;
        for _ in 0..n.min(32) {
            value = (value << 1) | u32::from(self.bit()?);
        }
        Ok(value)
    }

    /// `uvlc()` (AV1 spec 4.10.3).
    fn uvlc(&mut self) -> Result<u32> {
        let mut leading_zeros = 0;
        while !self.bit()? {
            leading_zeros += 1;
            if leading_zeros >= 32 {
                return Ok(u32::MAX);
            }
        }
        let value = self.bits(leading_zeros)?;
        Ok(value.saturating_add((1 << leading_zeros) - 1))
    }
}
