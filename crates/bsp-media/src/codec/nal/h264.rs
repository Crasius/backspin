//! The parameter sets and the slice header of H.264 (ITU-T H.264, 7.3.2 and 7.3.3): what a
//! graphics card's decoder is told about a picture besides its slices, and the picture facts the
//! container needs.
//!
//! - **Frames only.** The recorder's encoders code whole frames of one slice group. A set or a slice
//!   that says otherwise (fields, slice groups) is [`MediaError::Unsupported`].
//! - **The slice header** ([`SliceHeader`]) is read up to `dec_ref_pic_marking()`: the card reads the
//!   rest itself.
//! - Written from the recommendation; the names are its own. A damaged set or header ends in an
//!   error, never in a panic (RS-DONT-04).

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use super::sps::{chroma_of, crop_units, cropped, depth_of, origin, vui_colours};
use crate::codec::PictureInfo;
use crate::codec::bits::{Bits, rbsp};
use crate::error::{MediaError, Result};

/// The scaling lists of a set, in the order they are coded (zigzag): six of 4x4, then those of 8x8
/// for luma, intra and inter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScalingLists {
    pub four: [[u8; 16]; 6],
    pub eight: [[u8; 64]; 2],
}

impl ScalingLists {
    const FLAT: Self = Self { four: [[16; 16]; 6], eight: [[16; 64]; 2] };
    /// What a list that is not coded falls back to (Table 7-2, rule A).
    const DEFAULT: Self = {
        let [intra, inter] = DEFAULT_4X4;
        Self { four: [intra, intra, intra, inter, inter, inter], eight: DEFAULT_8X8 }
    };
}

/// Table 7-3 and 7-4: the default lists, in zigzag order.
const DEFAULT_4X4: [[u8; 16]; 2] = [
    [6, 13, 13, 20, 20, 20, 28, 28, 28, 28, 32, 32, 32, 37, 37, 42],
    [10, 14, 14, 20, 20, 20, 24, 24, 24, 24, 27, 27, 27, 30, 30, 34],
];
const DEFAULT_8X8: [[u8; 64]; 2] = [
    [
        6, 10, 10, 13, 11, 13, 16, 16, 16, 16, 18, 18, 18, 18, 18, 23, 23, 23, 23, 23, 23, 25, 25,
        25, 25, 25, 25, 25, 27, 27, 27, 27, 27, 27, 27, 27, 29, 29, 29, 29, 29, 29, 29, 31, 31, 31,
        31, 31, 31, 33, 33, 33, 33, 33, 36, 36, 36, 36, 38, 38, 38, 40, 40, 42,
    ],
    [
        9, 13, 13, 15, 13, 15, 17, 17, 17, 17, 19, 19, 19, 19, 19, 21, 21, 21, 21, 21, 21, 22, 22,
        22, 22, 22, 22, 22, 24, 24, 24, 24, 24, 24, 24, 24, 25, 25, 25, 25, 25, 25, 25, 27, 27, 27,
        27, 27, 27, 28, 28, 28, 28, 28, 30, 30, 30, 30, 32, 32, 32, 33, 33, 35,
    ],
];

/// How the order of the pictures is coded (8.2.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PictureOrder {
    /// Type 0: the low bits stand in the slice header.
    Lsb { log2_max: u8 },
    /// Type 1: from the frame number and a cycle of offsets.
    Cycle {
        always_zero: bool,
        non_reference: i32,
        top_to_bottom: i32,
        /// `offset_for_ref_frame`.
        offsets: Vec<i32>,
    },
    /// Type 2: the order of decoding.
    Decoding,
}

/// What the pictures of a sequence need of a decoder (E.2.1, `bitstream_restriction`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buffering {
    /// `max_num_reorder_frames`: the most frames that are decoded before one and shown after it.
    pub reordered: u8,
    /// `max_dec_frame_buffering`: the most a decoder keeps, references and those that wait.
    pub frames: u8,
}

/// A sequence parameter set.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "the flags of the recommendation's syntax")]
pub struct Sps {
    pub info: PictureInfo,
    /// The first sample that is shown, after cropping.
    pub origin: (u32, u32),
    /// `profile_idc`, the constraint flags and `level_idc`, as `avcC` repeats them.
    pub profile: [u8; 3],
    pub id: u8,
    pub chroma_format_idc: u8,
    pub separate_colour_plane: bool,
    pub bit_depth_chroma: u8,
    /// `qpprime_y_zero_transform_bypass_flag`: blocks may be coded without loss.
    pub transform_bypass: bool,
    /// The lists the set codes, if it does.
    pub lists: Option<ScalingLists>,
    pub log2_max_frame_num: u8,
    pub order: PictureOrder,
    pub max_num_ref_frames: u8,
    /// `gaps_in_frame_num_value_allowed_flag`: frames may be missing that others count on.
    pub gaps_in_frame_num: bool,
    pub width_mbs: u16,
    pub height_mbs: u16,
    pub frame_mbs_only: bool,
    pub direct_8x8_inference: bool,
    /// As the set says it; [`Sps::buffering`] knows it for every set.
    pub restriction: Option<Buffering>,
}

impl Sps {
    /// What a decoder has to keep. A set that does not say it leaves a decoder with as much as its level
    /// allows (A.3.1), unless its frames are shown in the order of decoding.
    pub fn buffering(&self) -> Buffering {
        let references = self.max_num_ref_frames;
        let said = match (&self.order, self.restriction) {
            (PictureOrder::Decoding, _) => Buffering { reordered: 0, frames: references },
            (_, Some(said)) => said,
            (_, None) => {
                let blocks = u32::from(self.width_mbs) * u32::from(self.height_mbs);
                let most = most_blocks(self.profile[2]) / blocks.max(1);
                let frames = u8::try_from(most.min(16)).unwrap_or(16);
                Buffering { reordered: frames, frames }
            }
        };
        let frames = if said.reordered == 0 { references } else { said.frames.max(references) };
        Buffering { frames, ..said }
    }
}

/// `MaxDpbMbs` (Table A-1) of a `level_idc`. Level 1b counts as 1.1: a picture more does no harm.
const fn most_blocks(level: u8) -> u32 {
    match level {
        ..=10 => 396,
        11 => 900,
        12..=20 => 2_376,
        21 => 4_752,
        22..=30 => 8_100,
        31 => 18_000,
        32 => 20_480,
        33..=41 => 32_768,
        42 => 34_816,
        43..=50 => 110_400,
        51..=59 => 184_320,
        _ => 696_320,
    }
}

/// A picture parameter set, with the lists that hold for its pictures.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "the flags of the recommendation's syntax")]
pub struct Pps {
    pub id: u8,
    pub sps_id: u8,
    pub entropy_coding_mode: bool,
    /// `bottom_field_pic_order_in_frame_present_flag`.
    pub bottom_order_present: bool,
    pub num_ref_idx_active_minus1: [u8; 2],
    pub weighted_pred: bool,
    pub weighted_bipred_idc: u8,
    pub init_qp_minus26: i8,
    pub init_qs_minus26: i8,
    /// `chroma_qp_index_offset` and `second_chroma_qp_index_offset`.
    pub chroma_qp_index_offsets: [i8; 2],
    pub deblocking_control_present: bool,
    pub constrained_intra_pred: bool,
    pub redundant_pic_cnt_present: bool,
    pub transform_8x8_mode: bool,
    pub lists: ScalingLists,
}

/// One `memory_management_control_operation` (7.4.3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marking {
    /// 1: a short-term reference goes, named by `difference_of_pic_nums_minus1`.
    DropShort(u32),
    /// 2: a long-term reference goes, named by its `LongTermPicNum`.
    DropLong(u32),
    /// 3: a short-term reference becomes the long-term one of this index.
    MakeLong(u32, u32),
    /// 4: the long-term indices from this one on go.
    LimitLong(u32),
    /// 5: every reference goes, and the counters start again.
    Clear,
    /// 6: this picture becomes the long-term reference of this index.
    KeepLong(u32),
}

/// What a reference picture does to the references before it (7.3.3.3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum References {
    /// An IDR picture: they all go; `long_term_reference_flag` for the picture itself.
    Idr {
        long: bool,
    },
    /// The oldest short-term one goes when there is no room.
    #[default]
    Sliding,
    Marked(Vec<Marking>),
}

/// The start of a slice header (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SliceHeader {
    pub first_mb: u32,
    pub is_intra: bool,
    pub pps_id: u8,
    pub is_idr: bool,
    /// Tells an IDR picture from the one before it; 0 for any other picture.
    pub idr_pic_id: u32,
    /// `nal_ref_idc` is not zero: later pictures may refer to this one.
    pub is_reference: bool,
    pub frame_num: u32,
    pub pic_order_cnt_lsb: u32,
    pub delta_pic_order_cnt_bottom: i32,
    pub delta_pic_order_cnt: [i32; 2],
    pub references: References,
}

/// `scaling_list()` (7.3.2.1.1.1); `None` when it says the default one.
fn scaling_list<const N: usize>(b: &mut Bits<'_>) -> Result<Option<[u8; N]>> {
    let mut values = [0; N];
    let (mut last, mut next) = (8_i32, 8_i32);
    for (at, value) in values.iter_mut().enumerate() {
        if next != 0 {
            next = last.wrapping_add(b.se()?).rem_euclid(256);
            if at == 0 && next == 0 {
                return Ok(None);
            }
        }
        if next != 0 {
            last = next;
        }
        *value = u8::try_from(last).unwrap_or(16);
    }
    Ok(Some(values))
}

/// The lists of a set (7.3.2.1.1 and 7.3.2.2): a list that is not there falls back to the one
/// before it, the first of each kind to `base` (Table 7-2). `eight` 8x8 lists are coded.
fn scaling_lists(b: &mut Bits<'_>, base: &ScalingLists, eight: usize) -> Result<ScalingLists> {
    let mut lists = *base;
    let mut previous = [0; 16];
    for (at, list) in lists.four.iter_mut().enumerate() {
        let default = DEFAULT_4X4.get(at / 3).copied().unwrap_or([16; 16]);
        if b.flag()? {
            *list = scaling_list(b)?.unwrap_or(default);
        } else if at % 3 != 0 {
            *list = previous;
        }
        previous = *list;
    }
    for at in 0..eight {
        let default = DEFAULT_8X8.get(at % 2).copied().unwrap_or([16; 64]);
        let coded = if b.flag()? { Some(scaling_list(b)?.unwrap_or(default)) } else { None };
        // The lists of the chroma planes, for 4:4:4 alone, are read over.
        if let Some((list, coded)) = lists.eight.get_mut(at).zip(coded) {
            *list = coded;
        }
    }
    Ok(lists)
}

/// Whether a set of this `profile_idc` holds the chroma format and the scaling lists.
fn is_high(profile_idc: u8) -> bool {
    matches!(profile_idc, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135)
}

/// Reads a sequence parameter set, NAL header included.
pub fn sps(nal: &[u8]) -> Result<Sps> {
    let data = rbsp(nal.get(1..).ok_or(MediaError::Truncated("SPS"))?);
    let mut b = Bits::new(&data);
    let profile = [b.byte()?, b.byte()?, b.byte()?];
    let id = b.ue_to(31)?;
    let (mut format, mut separate_colour_plane, mut luma, mut bit_depth_chroma) = (1, false, 8, 8);
    let (mut transform_bypass, mut lists) = (false, None);
    if is_high(profile[0]) {
        format = b.ue_to(3)?;
        separate_colour_plane = format == 3 && b.flag()?;
        luma = depth_of(b.ue()?)?;
        bit_depth_chroma = depth_of(b.ue()?)?;
        transform_bypass = b.flag()?;
        if b.flag()? {
            let eight = if format == 3 { 6 } else { 2 };
            lists = Some(scaling_lists(&mut b, &ScalingLists::DEFAULT, eight)?);
        }
    }
    let chroma = chroma_of(format)?;
    let log2_max_frame_num = b.ue_to(12)? + 4;
    let order = picture_order(&mut b)?;
    let max_num_ref_frames = b.ue_to(16)?;
    let gaps_in_frame_num = b.flag()?;
    let width_mbs = b.ue()?.saturating_add(1);
    let height_units = b.ue()?.saturating_add(1);
    let frame_mbs_only = b.flag()?;
    if !frame_mbs_only {
        b.flag()?; // mb_adaptive_frame_field_flag
    }
    let direct_8x8_inference = b.flag()?;
    let [left, right, top, bottom] =
        if b.flag()? { [b.ue()?, b.ue()?, b.ue()?, b.ue()?] } else { [0; 4] };
    let fields = if frame_mbs_only { 1 } else { 2 };
    let (unit_x, unit_y) = crop_units(chroma);
    let size = |mbs: u32| mbs.checked_mul(16).ok_or(MediaError::Malformed("SPS size"));
    let height_mbs = height_units.checked_mul(fields).ok_or(MediaError::Malformed("SPS size"))?;
    let width = cropped(size(width_mbs)?, unit_x, left, right)?;
    let height = cropped(size(height_mbs)?, unit_y * fields, top, bottom)?;
    let (mut color, mut full_range, mut restriction) = (None, false, None);
    if b.flag()? {
        (color, full_range) = vui_colours(&mut b)?;
        // A set that ends early says nothing about its pictures.
        restriction = bitstream_restriction(&mut b).ok().flatten();
    }
    let mbs = |count| u16::try_from(count).map_err(|_| MediaError::TooLarge("H.264 picture"));
    Ok(Sps {
        info: PictureInfo { width, height, bit_depth: luma, chroma, color, full_range },
        origin: origin(chroma, fields, left, top),
        profile,
        id,
        chroma_format_idc: format,
        separate_colour_plane,
        bit_depth_chroma,
        transform_bypass,
        lists,
        log2_max_frame_num,
        order,
        max_num_ref_frames,
        gaps_in_frame_num,
        width_mbs: mbs(width_mbs)?,
        height_mbs: mbs(height_mbs)?,
        frame_mbs_only,
        direct_8x8_inference,
        restriction,
    })
}

/// The rest of `vui_parameters()` (E.1.1) behind the colours.
fn bitstream_restriction(b: &mut Bits<'_>) -> Result<Option<Buffering>> {
    if b.flag()? {
        for _ in ["top", "bottom"] {
            b.ue()?; // chroma_sample_loc_type
        }
    }
    if b.flag()? {
        b.skip(65)?; // timing_info
    }
    let mut has_hrd = false;
    for _ in ["nal", "vcl"] {
        if b.flag()? {
            has_hrd = true;
            hrd(b)?;
        }
    }
    if has_hrd {
        b.flag()?; // low_delay_hrd_flag
    }
    b.flag()?; // pic_struct_present_flag
    if !b.flag()? {
        return Ok(None);
    }
    b.flag()?; // motion_vectors_over_pic_boundaries_flag
    for _ in 0..4 {
        b.ue()?; // the most bytes and bits, and the longest vectors
    }
    Ok(Some(Buffering { reordered: b.ue_to(16)?, frames: b.ue_to(16)? }))
}

/// `hrd_parameters()` (E.1.2), read over.
fn hrd(b: &mut Bits<'_>) -> Result<()> {
    let count = b.ue_to(31)?;
    b.skip(8)?;
    for _ in 0..=count {
        b.ue()?; // bit_rate_value
        b.ue()?; // cpb_size_value
        b.flag()?; // cbr_flag
    }
    b.skip(20)
}

fn picture_order(b: &mut Bits<'_>) -> Result<PictureOrder> {
    Ok(match b.ue_to(2)? {
        0 => PictureOrder::Lsb { log2_max: b.ue_to(12)? + 4 },
        1 => {
            let always_zero = b.flag()?;
            let (non_reference, top_to_bottom) = (b.se()?, b.se()?);
            let offsets = (0..b.count()?).map(|_| b.se()).collect::<Result<_>>()?;
            PictureOrder::Cycle { always_zero, non_reference, top_to_bottom, offsets }
        }
        _ => PictureOrder::Decoding,
    })
}

/// Whether anything but the trailing bits follows in `data` (`more_rbsp_data()`).
fn has_more(b: &Bits<'_>, data: &[u8]) -> bool {
    let last = data.iter().rposition(|byte| *byte != 0);
    let Some((at, byte)) = last.and_then(|at| data.get(at).map(|byte| (at, *byte))) else {
        return false;
    };
    let stop = at * 8 + 7 - usize::try_from(byte.trailing_zeros()).unwrap_or(0);
    b.position() < stop
}

/// Reads a picture parameter set, NAL header included; `sps` finds the sequence it refers to.
#[expect(clippy::similar_names, reason = "the recommendation's names")]
pub fn pps<'a>(nal: &[u8], sps: impl Fn(u8) -> Option<&'a Sps>) -> Result<Pps> {
    let data = rbsp(nal.get(1..).ok_or(MediaError::Truncated("PPS"))?);
    let mut b = Bits::new(&data);
    let id = b.ue_to(u8::MAX)?;
    let sps_id = b.ue_to(31)?;
    let sequence = sps(sps_id).ok_or(MediaError::Malformed("PPS without its SPS"))?;
    let entropy_coding_mode = b.flag()?;
    let bottom_order_present = b.flag()?;
    if b.ue()? > 0 {
        return Err(MediaError::Unsupported("H.264 slice groups"));
    }
    let num_ref_idx_active_minus1 = [b.ue_to(31)?, b.ue_to(31)?];
    let weighted_pred = b.flag()?;
    let weighted_bipred_idc = b.small(2)?;
    let (init_qp_minus26, init_qs_minus26) = (b.small_se()?, b.small_se()?);
    let offset = b.small_se()?;
    let deblocking_control_present = b.flag()?;
    let constrained_intra_pred = b.flag()?;
    let redundant_pic_cnt_present = b.flag()?;
    let (mut transform_8x8_mode, mut lists, mut second) = (false, sequence.lists, offset);
    if has_more(&b, &data) {
        transform_8x8_mode = b.flag()?;
        if b.flag()? {
            let eight = match (transform_8x8_mode, sequence.chroma_format_idc) {
                (false, _) => 0,
                (true, 3) => 6,
                (true, _) => 2,
            };
            let base = sequence.lists.unwrap_or(ScalingLists::DEFAULT);
            lists = Some(scaling_lists(&mut b, &base, eight)?);
        }
        second = b.small_se()?;
    }
    Ok(Pps {
        id,
        sps_id,
        entropy_coding_mode,
        bottom_order_present,
        num_ref_idx_active_minus1,
        weighted_pred,
        weighted_bipred_idc,
        init_qp_minus26,
        init_qs_minus26,
        chroma_qp_index_offsets: [offset, second],
        deblocking_control_present,
        constrained_intra_pred,
        redundant_pic_cnt_present,
        transform_8x8_mode,
        lists: lists.unwrap_or(ScalingLists::FLAT),
    })
}

/// The `pic_parameter_set_id` of a slice, NAL header included: it says which sets the rest is read
/// with.
pub fn slice_pps_id(nal: &[u8]) -> Result<u8> {
    // The start of a header is far shorter than this, emulation prevention included.
    let start = nal.get(1..).ok_or(MediaError::Truncated("slice"))?;
    let data = rbsp(start.get(..32).unwrap_or(start));
    let mut b = Bits::new(&data);
    b.ue()?; // first_mb_in_slice
    b.ue()?; // slice_type
    b.ue_to(u8::MAX)
}

/// Reads the header of a slice of a frame, NAL header included, with the sets it refers to.
pub fn slice(nal: &[u8], sps: &Sps, pps: &Pps) -> Result<SliceHeader> {
    let first = nal.first().copied().ok_or(MediaError::Truncated("slice"))?;
    let (is_idr, is_reference) = (first & 0x1f == 5, first & 0x60 != 0);
    let start = nal.get(1..).unwrap_or_default();
    // The longest header (two prediction weight tables of 32 entries) stays below this.
    let data = rbsp(start.get(..2048).unwrap_or(start));
    let mut b = Bits::new(&data);
    let first_mb = b.ue()?;
    let kind = b.ue_to(9)? % 5;
    let pps_id = b.ue_to(u8::MAX)?;
    if sps.separate_colour_plane {
        b.bits(2)?; // colour_plane_id
    }
    let frame_num = b.bits(u32::from(sps.log2_max_frame_num))?;
    if !sps.frame_mbs_only && b.flag()? {
        return Err(MediaError::Unsupported("H.264 fields"));
    }
    let idr_pic_id = if is_idr { b.ue()? } else { 0 };
    let (mut lsb, mut bottom, mut delta) = (0, 0, [0; 2]);
    match sps.order {
        PictureOrder::Lsb { log2_max } => {
            lsb = b.bits(u32::from(log2_max))?;
            bottom = if pps.bottom_order_present { b.se()? } else { 0 };
        }
        PictureOrder::Cycle { always_zero: false, .. } => {
            delta[0] = b.se()?;
            delta[1] = if pps.bottom_order_present { b.se()? } else { 0 };
        }
        PictureOrder::Cycle { .. } | PictureOrder::Decoding => {}
    }
    if pps.redundant_pic_cnt_present && b.ue()? > 0 {
        return Err(MediaError::Unsupported("H.264 redundant slices"));
    }
    if is_reference {
        prediction(&mut b, sps, pps, kind)?;
    }
    Ok(SliceHeader {
        first_mb,
        is_intra: matches!(kind, 2 | 4),
        pps_id,
        is_idr,
        idr_pic_id,
        is_reference,
        frame_num,
        pic_order_cnt_lsb: lsb,
        delta_pic_order_cnt_bottom: bottom,
        delta_pic_order_cnt: delta,
        references: if is_reference { marking(&mut b, is_idr)? } else { References::Sliding },
    })
}

/// Reads over what stands between the picture order and the marking: the active references, the
/// order of the lists and the prediction weights. `kind` is `slice_type % 5`: P, B, I, SP, SI.
fn prediction(b: &mut Bits<'_>, sps: &Sps, pps: &Pps, kind: u8) -> Result<()> {
    if matches!(kind, 2 | 4) {
        return Ok(());
    }
    let is_b = kind == 1;
    if is_b {
        b.flag()?; // direct_spatial_mv_pred_flag
    }
    let mut active = pps.num_ref_idx_active_minus1;
    if b.flag()? {
        active[0] = b.ue_to(31)?;
        if is_b {
            active[1] = b.ue_to(31)?;
        }
    }
    let lists = if is_b { 2 } else { 1 };
    for _ in 0..lists {
        if b.flag()? {
            // Each command names one reference, so a list has at most 33 with its end.
            for _ in 0..67 {
                if b.ue_to(5)? == 3 {
                    break;
                }
                b.ue()?;
            }
        }
    }
    if (pps.weighted_pred && !is_b) || (pps.weighted_bipred_idc == 1 && is_b) {
        let coloured = sps.chroma_format_idc != 0 && !sps.separate_colour_plane;
        b.ue()?; // luma_log2_weight_denom
        if coloured {
            b.ue()?; // chroma_log2_weight_denom
        }
        for count in active.into_iter().take(lists) {
            for _ in 0..=count {
                // A weight and an offset per plane.
                let luma = if b.flag()? { 2 } else { 0 };
                (0..luma).try_for_each(|_| b.se().map(drop))?;
                let chroma = if coloured && b.flag()? { 4 } else { 0 };
                (0..chroma).try_for_each(|_| b.se().map(drop))?;
            }
        }
    }
    Ok(())
}

/// `dec_ref_pic_marking()` (7.3.3.3).
fn marking(b: &mut Bits<'_>, is_idr: bool) -> Result<References> {
    if is_idr {
        b.flag()?; // no_output_of_prior_pics_flag
        return Ok(References::Idr { long: b.flag()? });
    }
    if !b.flag()? {
        return Ok(References::Sliding);
    }
    let mut commands = Vec::new();
    // One command per reference and those for the picture itself: more cannot stand here.
    while commands.len() < 64 {
        commands.push(match b.ue()? {
            0 => return Ok(References::Marked(commands)),
            1 => Marking::DropShort(b.ue()?),
            2 => Marking::DropLong(b.ue()?),
            3 => Marking::MakeLong(b.ue()?, b.ue()?),
            4 => Marking::LimitLong(b.ue()?),
            5 => Marking::Clear,
            6 => Marking::KeepLong(b.ue()?),
            _ => return Err(MediaError::Malformed("H.264 reference marking")),
        });
    }
    Err(MediaError::Malformed("H.264 reference marking"))
}
