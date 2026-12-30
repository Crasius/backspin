//! The AV1 sequence header (AV1 spec 5.5): the fields that fill the `av1C` record and the `av01`
//! sample entry, the colour description the thumbnail converter needs, and what the frame headers
//! after it are read with (`super::frame`).
//!
//! Written from the spec and checked field by field against rav1d's `parse_seq_hdr`
//! (`rav1d-1.1.0/src/obu.rs`) while rav1d was the crate's decoder; it left with every CPU video
//! decoder, and the tests check the header against the fixture stream's known format.

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use crate::codec::bits::Bits;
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

/// `seq_force_screen_content_tools` and `seq_force_integer_mv` when each frame says it.
pub(super) const SELECT: u8 = 2;

/// One operating point: the layers it is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperatingPoint {
    pub idc: u32,
    /// `decoder_model_present_for_this_op`.
    pub has_decoder_model: bool,
}

impl OperatingPoint {
    /// Whether it holds the OBUs of a temporal and spatial layer; without layers it holds all.
    pub fn holds(self, (temporal, spatial): (u32, u32)) -> bool {
        self.idc == 0 || (self.idc >> temporal & 1 == 1 && self.idc >> (spatial + 8) & 1 == 1)
    }
}

/// The whole sequence header: what the container uses, and what the frames are read and decoded
/// with.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "the flags of the spec's syntax")]
pub struct Sequence {
    pub info: SequenceInfo,
    pub operating_points: Vec<OperatingPoint>,
    /// `decoder_model_info_present_flag`, with the lengths of the times the frame headers hold.
    pub has_decoder_model: bool,
    pub equal_picture_interval: bool,
    pub buffer_removal_time_bits: u32,
    pub presentation_time_bits: u32,
    pub width_bits: u32,
    pub height_bits: u32,
    pub has_frame_ids: bool,
    pub frame_id_bits: u32,
    pub delta_frame_id_bits: u32,
    pub use_128x128_superblock: bool,
    pub has_filter_intra: bool,
    pub has_intra_edge_filter: bool,
    pub has_interintra_compound: bool,
    pub has_masked_compound: bool,
    pub has_warped_motion: bool,
    pub has_dual_filter: bool,
    /// 0 without order hints.
    pub order_hint_bits: u32,
    pub has_jnt_comp: bool,
    pub has_ref_frame_mvs: bool,
    /// 0 or 1 for every frame, 2 when each frame says it.
    pub force_screen_content_tools: u8,
    pub force_integer_mv: u8,
    pub has_superres: bool,
    pub has_cdef: bool,
    pub has_restoration: bool,
    pub separate_uv_delta_q: bool,
    pub has_film_grain: bool,
}

impl Sequence {
    /// Reads `sequence_header_obu()` (AV1 spec 5.5).
    pub fn read(payload: &[u8]) -> Result<Self> {
        let mut b = Bits::new(payload);
        let profile = b.small(3)?;
        if profile > 2 {
            return Err(MediaError::Unsupported("AV1 profile"));
        }
        let _still_picture = b.flag()?;
        let reduced = b.flag()?;
        let points = if reduced { Points::still(b.small(5)?) } else { Points::read(&mut b)? };
        let width_bits = b.bits(4)? + 1;
        let height_bits = b.bits(4)? + 1;
        let max_width = b.bits(width_bits)? + 1;
        let max_height = b.bits(height_bits)? + 1;
        let has_frame_ids = !reduced && b.flag()?;
        let (mut delta_frame_id_bits, mut frame_id_bits) = (0, 0);
        if has_frame_ids {
            delta_frame_id_bits = b.bits(4)? + 2;
            frame_id_bits = b.bits(3)? + delta_frame_id_bits + 1;
        }
        let use_128x128_superblock = b.flag()?;
        let (has_filter_intra, has_intra_edge_filter) = (b.flag()?, b.flag()?);
        let tools = if reduced { Tools::STILL } else { Tools::read(&mut b)? };
        let (has_superres, has_cdef, has_restoration) = (b.flag()?, b.flag()?, b.flag()?);
        let color = color_config(&mut b, profile)?;
        let has_film_grain = b.flag()?;
        let info = SequenceInfo {
            profile,
            level: points.level,
            tier: points.tier,
            bit_depth: color.bit_depth,
            chroma: color.chroma,
            chroma_sample_position: color.chroma_sample_position,
            max_width,
            max_height,
            color: color.description,
            full_range: color.full_range,
            reduced_still_picture_header: reduced,
        };
        Ok(Self {
            info,
            operating_points: points.all,
            has_decoder_model: points.has_decoder_model,
            equal_picture_interval: points.equal_picture_interval,
            buffer_removal_time_bits: points.buffer_removal_time_bits,
            presentation_time_bits: points.presentation_time_bits,
            width_bits,
            height_bits,
            has_frame_ids,
            frame_id_bits,
            delta_frame_id_bits,
            use_128x128_superblock,
            has_filter_intra,
            has_intra_edge_filter,
            has_interintra_compound: tools.interintra_compound,
            has_masked_compound: tools.masked_compound,
            has_warped_motion: tools.warped_motion,
            has_dual_filter: tools.dual_filter,
            order_hint_bits: tools.order_hint_bits,
            has_jnt_comp: tools.jnt_comp,
            has_ref_frame_mvs: tools.ref_frame_mvs,
            force_screen_content_tools: tools.screen_content,
            force_integer_mv: tools.integer_mv,
            has_superres,
            has_cdef,
            has_restoration,
            separate_uv_delta_q: color.separate_uv_delta_q,
            has_film_grain,
        })
    }
}

/// The tools a still picture's header leaves out.
#[expect(clippy::struct_excessive_bools, reason = "the flags of the spec's syntax")]
struct Tools {
    interintra_compound: bool,
    masked_compound: bool,
    warped_motion: bool,
    dual_filter: bool,
    order_hint_bits: u32,
    jnt_comp: bool,
    ref_frame_mvs: bool,
    /// `seq_force_screen_content_tools` and `seq_force_integer_mv`.
    screen_content: u8,
    integer_mv: u8,
}

impl Tools {
    const STILL: Self = Self {
        interintra_compound: false,
        masked_compound: false,
        warped_motion: false,
        dual_filter: false,
        order_hint_bits: 0,
        jnt_comp: false,
        ref_frame_mvs: false,
        screen_content: SELECT,
        integer_mv: SELECT,
    };

    fn read(b: &mut Bits<'_>) -> Result<Self> {
        let (interintra_compound, masked_compound) = (b.flag()?, b.flag()?);
        let (warped_motion, dual_filter) = (b.flag()?, b.flag()?);
        let order_hint = b.flag()?;
        let jnt_comp = order_hint && b.flag()?;
        let ref_frame_mvs = order_hint && b.flag()?;
        let screen_content = if b.flag()? { SELECT } else { b.small(1)? };
        let integer_mv = if screen_content == 0 || b.flag()? { SELECT } else { b.small(1)? };
        let order_hint_bits = if order_hint { b.bits(3)? + 1 } else { 0 };
        Ok(Self {
            interintra_compound,
            masked_compound,
            warped_motion,
            dual_filter,
            order_hint_bits,
            jnt_comp,
            ref_frame_mvs,
            screen_content,
            integer_mv,
        })
    }
}

/// Timing, decoder model and operating points.
struct Points {
    /// `seq_level_idx[0]` and `seq_tier[0]`.
    level: u8,
    tier: u8,
    all: Vec<OperatingPoint>,
    has_decoder_model: bool,
    equal_picture_interval: bool,
    buffer_removal_time_bits: u32,
    presentation_time_bits: u32,
}

impl Points {
    fn still(level: u8) -> Self {
        Self {
            level,
            tier: 0,
            all: vec![OperatingPoint { idc: 0, has_decoder_model: false }],
            has_decoder_model: false,
            equal_picture_interval: false,
            buffer_removal_time_bits: 0,
            presentation_time_bits: 0,
        }
    }

    fn read(b: &mut Bits<'_>) -> Result<Self> {
        let mut points = Self::still(0);
        points.all.clear();
        let mut buffer_delay_length = 0;
        if b.flag()? {
            // timing_info()
            b.bits(32)?; // num_units_in_display_tick
            b.bits(32)?; // time_scale
            points.equal_picture_interval = b.flag()?;
            if points.equal_picture_interval {
                b.uvlc()?; // num_ticks_per_picture_minus_1
            }
            points.has_decoder_model = b.flag()?;
            if points.has_decoder_model {
                buffer_delay_length = b.bits(5)? + 1;
                b.bits(32)?; // num_units_in_decoding_tick
                points.buffer_removal_time_bits = b.bits(5)? + 1;
                points.presentation_time_bits = b.bits(5)? + 1;
            }
        }
        let initial_display_delay_present = b.flag()?;
        for at in 0..=b.bits(5)? {
            let idc = b.bits(12)?;
            let level = b.small(5)?;
            let tier = if level > 7 { b.small(1)? } else { 0 };
            let has_decoder_model = points.has_decoder_model && b.flag()?;
            if has_decoder_model {
                b.bits(buffer_delay_length)?; // decoder_buffer_delay
                b.bits(buffer_delay_length)?; // encoder_buffer_delay
                b.flag()?; // low_delay_mode_flag
            }
            if initial_display_delay_present && b.flag()? {
                b.bits(4)?;
            }
            if at == 0 {
                (points.level, points.tier) = (level, tier);
            }
            points.all.push(OperatingPoint { idc, has_decoder_model });
        }
        Ok(points)
    }
}

struct ColorConfig {
    bit_depth: u8,
    chroma: Chroma,
    chroma_sample_position: u8,
    description: Option<ColorDescription>,
    full_range: bool,
    separate_uv_delta_q: bool,
}

/// `color_config()` (AV1 spec 5.5.2).
fn color_config(b: &mut Bits<'_>, profile: u8) -> Result<ColorConfig> {
    let high_bitdepth = b.flag()?;
    let twelve_bit = profile == 2 && high_bitdepth && b.flag()?;
    let bit_depth = if twelve_bit {
        12
    } else if high_bitdepth {
        10
    } else {
        8
    };
    let mono = profile != 1 && b.flag()?;
    let description = if b.flag()? {
        Some(ColorDescription { primaries: b.byte()?, transfer: b.byte()?, matrix: b.byte()? })
    } else {
        None
    };
    let mut config = ColorConfig {
        bit_depth,
        chroma: Chroma::Yuv420,
        chroma_sample_position: 0,
        description,
        full_range: false,
        separate_uv_delta_q: false,
    };
    if mono {
        config.full_range = b.flag()?;
        config.chroma = Chroma::Mono;
        return Ok(config);
    }
    // BT.709 primaries, sRGB transfer and the identity matrix: 4:4:4 RGB, full range.
    if description.is_some_and(|d| d.primaries == 1 && d.transfer == 13 && d.matrix == 0) {
        config.full_range = true;
        config.chroma = Chroma::Yuv444;
    } else {
        config.full_range = b.flag()?;
        let (ss_x, ss_y) = match profile {
            0 => (true, true),
            1 => (false, false),
            _ if bit_depth == 12 => {
                let ss_x = b.flag()?;
                (ss_x, ss_x && b.flag()?)
            }
            _ => (true, false),
        };
        config.chroma = match (ss_x, ss_y) {
            (true, true) => Chroma::Yuv420,
            (true, false) => Chroma::Yuv422,
            _ => Chroma::Yuv444,
        };
        if ss_x && ss_y {
            config.chroma_sample_position = b.small(2)?;
        }
    }
    config.separate_uv_delta_q = b.flag()?;
    Ok(config)
}
