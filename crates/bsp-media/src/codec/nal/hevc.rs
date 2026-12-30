//! The parameter sets and the slice header of HEVC (ITU-T H.265, 7.3.2 and 7.3.6): what a graphics
//! card's decoder is told about a picture besides its slices, and the picture facts the container
//! needs.
//!
//! - **The slice header** ([`SliceHeader`]) is read up to the reference picture sets: the card
//!   reads the rest itself.
//! - **The range extension** (4:4:4 and more than 10 bits) is read in both sets; the extensions for
//!   layers, 3D and screen content are not, and a set that uses one is
//!   [`MediaError::Unsupported`].
//! - Written from the recommendation; the names are its own. A damaged set or header ends in an
//!   error, never in a panic (RS-DONT-04).

#![warn(clippy::string_slice, clippy::indexing_slicing)]

mod scaling;
mod vui;

pub use scaling::ScalingLists;

use super::sps::{chroma_of, crop_units, cropped, depth_of, origin};
use crate::codec::PictureInfo;
use crate::codec::bits::{Bits, rbsp};
use crate::error::{MediaError, Result};

/// The most pictures one reference picture set names (`sps_max_dec_pic_buffering_minus1`).
const MAX_SET: usize = 16;

/// Pulse code modulated blocks (`pcm_enabled_flag`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pcm {
    pub luma_depth_minus1: u8,
    pub chroma_depth_minus1: u8,
    pub log2_min_size_minus3: u8,
    pub log2_diff_size: u8,
    pub loop_filter_disabled: bool,
}

/// A short-term reference picture set (7.4.8): the pictures before and after this one, by their
/// distance, nearest first, and whether this picture uses them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShortTermSet {
    before: ([(i32, bool); MAX_SET], usize),
    after: ([(i32, bool); MAX_SET], usize),
}

impl ShortTermSet {
    pub fn before(&self) -> &[(i32, bool)] {
        self.before.0.get(..self.before.1).unwrap_or_default()
    }

    pub fn after(&self) -> &[(i32, bool)] {
        self.after.0.get(..self.after.1).unwrap_or_default()
    }

    /// `NumDeltaPocs`.
    pub fn len(&self) -> usize {
        self.before.1 + self.after.1
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn push(list: &mut ([(i32, bool); MAX_SET], usize), picture: (i32, bool)) -> Result<()> {
        let slot = list.0.get_mut(list.1).ok_or(MediaError::Malformed("reference picture set"))?;
        *slot = picture;
        list.1 += 1;
        Ok(())
    }
}

/// `sps_range_extension()`: its nine flags, the first one in bit 0.
pub type SpsRange = u16;

/// `pps_range_extension()`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PpsRange {
    pub log2_max_transform_skip_size_minus2: u8,
    pub cross_component_prediction: bool,
    /// `diff_cu_chroma_qp_offset_depth`, `chroma_qp_offset_list_len_minus1` and the offsets of Cb
    /// and Cr, when the list is on.
    pub chroma_qp_offsets: Option<(u8, u8, [[i8; 6]; 2])>,
    pub log2_sao_offset_scale_luma: u8,
    pub log2_sao_offset_scale_chroma: u8,
}

/// The long-term references a sequence offers its slices: the low bits of each picture's order, and
/// whether the picture itself uses it.
pub type LongTermSets = Vec<(u32, bool)>;

/// A sequence parameter set.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "the flags of the recommendation's syntax")]
pub struct Sps {
    pub info: PictureInfo,
    /// The first sample that is shown, after cropping.
    pub origin: (u32, u32),
    /// The twelve bytes of the general profile, tier and level.
    pub profile: [u8; 12],
    /// `sps_max_sub_layers_minus1` and `sps_temporal_id_nesting_flag`.
    pub sub_layers: (u8, bool),
    pub id: u8,
    pub chroma_format_idc: u8,
    pub separate_colour_plane: bool,
    pub bit_depth_chroma: u8,
    /// The coded size, before cropping.
    pub coded: (u32, u32),
    pub log2_max_poc_lsb: u8,
    /// `sps_max_dec_pic_buffering_minus1` of the highest layer.
    pub max_dec_pic_buffering_minus1: u8,
    /// `sps_max_num_reorder_pics` of the highest layer: the most pictures that are decoded before one
    /// and shown after it.
    pub max_num_reorder: u8,
    pub log2_min_cb_minus3: u8,
    pub log2_diff_cb: u8,
    pub log2_min_tb_minus2: u8,
    pub log2_diff_tb: u8,
    pub transform_depth_inter: u8,
    pub transform_depth_intra: u8,
    /// `scaling_list_enabled_flag`, with the set's lists or the default ones.
    pub scaling: Option<ScalingLists>,
    pub amp: bool,
    pub sample_adaptive_offset: bool,
    pub pcm: Option<Pcm>,
    pub short_term_sets: Vec<ShortTermSet>,
    /// `long_term_ref_pics_present_flag`, with the pictures the set lists: the low bits of their
    /// order and whether they are used.
    pub long_term: Option<LongTermSets>,
    pub temporal_mvp: bool,
    pub strong_intra_smoothing: bool,
    pub range: SpsRange,
}

/// A picture parameter set.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "the flags of the recommendation's syntax")]
pub struct Pps {
    pub id: u8,
    pub sps_id: u8,
    pub dependent_slices: bool,
    pub output_flag_present: bool,
    pub extra_slice_header_bits: u8,
    pub sign_data_hiding: bool,
    pub cabac_init_present: bool,
    pub num_ref_idx_active_minus1: [u8; 2],
    pub init_qp_minus26: i8,
    pub constrained_intra_pred: bool,
    pub transform_skip: bool,
    /// `diff_cu_qp_delta_depth`, when `cu_qp_delta_enabled_flag` is set.
    pub cu_qp_delta_depth: Option<u8>,
    pub cb_qp_offset: i8,
    pub cr_qp_offset: i8,
    pub slice_chroma_qp_offsets_present: bool,
    pub weighted_pred: bool,
    pub weighted_bipred: bool,
    pub transquant_bypass: bool,
    pub entropy_coding_sync: bool,
    pub tiles: Option<Tiles>,
    pub loop_filter_across_slices: bool,
    pub deblocking_override: bool,
    pub deblocking_disabled: bool,
    pub beta_offset_div2: i8,
    pub tc_offset_div2: i8,
    /// The picture's own lists, before those of the sequence.
    pub scaling: Option<ScalingLists>,
    pub lists_modification_present: bool,
    pub log2_parallel_merge_level_minus2: u8,
    pub slice_header_extension_present: bool,
    pub range: PpsRange,
}

/// The tiles of a picture (`tiles_enabled_flag`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tiles {
    pub cols_minus1: u8,
    pub rows_minus1: u8,
    /// `column_width_minus1` and `row_height_minus1`, when the tiles are not evenly spaced.
    pub sizes: Option<(Vec<u16>, Vec<u16>)>,
    pub loop_filter_across: bool,
}

/// A long-term reference of a slice (7.4.7.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LongTerm {
    /// The low bits of its picture order, or how far it is from this picture in whole cycles of
    /// them besides (`DeltaPocMsbCycleLt`).
    pub poc_lsb: u32,
    pub msb_cycle: Option<u32>,
    pub is_used: bool,
}

/// The start of a slice segment header (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SliceHeader {
    pub is_first: bool,
    pub pps_id: u8,
    /// `slice_segment_address`: the first coding tree block, in the order of the tiles.
    pub address: u32,
    /// Whether the slice refers to no other picture; `None` for a dependent segment, which says what
    /// the one before it does.
    pub is_intra: Option<bool>,
    /// `pic_output_flag`: the picture is shown.
    pub is_output: bool,
    pub pic_order_cnt_lsb: u32,
    pub short_term: ShortTermSet,
    /// `NumDeltaPocs[RefRpsIdx]` and the bits of `st_ref_pic_set()`, when the set stands in the
    /// slice.
    pub short_term_in_slice: Option<(u8, u16)>,
    pub long_term: Vec<LongTerm>,
}

/// `nal_unit_type` and `TemporalId` of a NAL unit.
pub fn unit_type(nal: &[u8]) -> (u8, u8) {
    let byte = |at| nal.get(at).copied().unwrap_or(0);
    ((byte(0) >> 1) & 0x3f, (byte(1) & 7).saturating_sub(1))
}

/// Whether a picture of this `nal_unit_type` is a random access point (`BLA_W_LP` to
/// `RSV_IRAP_VCL23`).
pub fn is_irap(kind: u8) -> bool {
    (16..=23).contains(&kind)
}

/// Whether it is an instantaneous decoding refresh.
pub fn is_idr(kind: u8) -> bool {
    matches!(kind, 19 | 20)
}

fn store<T>(lists: &mut [T], at: usize, value: T) {
    if let Some(slot) = lists.get_mut(at) {
        *slot = value;
    }
}

/// `st_ref_pic_set(index)` (7.3.7); `sets` are the ones before it, `in_slice` for the one a slice
/// header holds. `NumDeltaPocs` of the set it is predicted from comes with it.
fn short_term_set(
    b: &mut Bits<'_>,
    sets: &[ShortTermSet],
    in_slice: bool,
) -> Result<(ShortTermSet, u8)> {
    let mut set = ShortTermSet::default();
    if !sets.is_empty() && b.flag()? {
        let back = if in_slice { usize::try_from(b.count()?).unwrap_or(0) + 1 } else { 1 };
        let from = sets.len().checked_sub(back).and_then(|at| sets.get(at));
        let from = from.ok_or(MediaError::Malformed("reference picture set"))?;
        let negative = b.flag()?;
        let distance = i32::try_from(b.count()? + 1).unwrap_or(1);
        let delta = if negative { -distance } else { distance };
        // The predicted set (7-61, 7-62): each picture of `from` and `from` itself, moved.
        let count = from.len();
        let mut flags = [(false, false); 2 * MAX_SET + 1];
        for slot in flags.iter_mut().take(count + 1) {
            let used = b.flag()?;
            *slot = (used, used || b.flag()?);
        }
        let flag = |at: usize| flags.get(at).copied().unwrap_or_default();
        let split = from.before.1;
        let mut moved = |at: usize, poc: i32, before: bool| {
            let (used, kept) = flag(at);
            let poc = poc + delta;
            match (kept, before) {
                (true, true) if poc < 0 => ShortTermSet::push(&mut set.before, (poc, used)),
                (true, false) if poc > 0 => ShortTermSet::push(&mut set.after, (poc, used)),
                _ => Ok(()),
            }
        };
        for (at, (poc, _)) in from.after().iter().enumerate().rev() {
            moved(split + at, *poc, true)?;
        }
        moved(count, 0, true)?;
        for (at, (poc, _)) in from.before().iter().enumerate() {
            moved(at, *poc, true)?;
        }
        for (at, (poc, _)) in from.before().iter().enumerate().rev() {
            moved(at, *poc, false)?;
        }
        moved(count, 0, false)?;
        for (at, (poc, _)) in from.after().iter().enumerate() {
            moved(split + at, *poc, false)?;
        }
        return Ok((set, u8::try_from(count).unwrap_or(0)));
    }
    let (before, after) = (b.count()?, b.count()?);
    for (count, sign, list) in [(before, -1, &mut set.before), (after, 1, &mut set.after)] {
        let mut poc = 0_i32;
        for _ in 0..count {
            let step = i32::try_from(b.ue()?).unwrap_or(i32::MAX).saturating_add(1);
            poc = poc.saturating_add(step.saturating_mul(sign));
            let used = b.flag()?;
            ShortTermSet::push(list, (poc, used))?;
        }
    }
    Ok((set, 0))
}

/// The reference picture sets a sequence offers its slices: the short-term ones, and the low bits of
/// the long-term ones with whether the picture itself uses them.
fn reference_sets(
    b: &mut Bits<'_>,
    log2_max_poc_lsb: u8,
) -> Result<(Vec<ShortTermSet>, Option<LongTermSets>)> {
    let mut short_term = Vec::new();
    for _ in 0..b.ue_to(64)? {
        let (set, _) = short_term_set(b, &short_term, false)?;
        short_term.push(set);
    }
    if !b.flag()? {
        return Ok((short_term, None));
    }
    let count = b.ue_to(32)?;
    let one = |_| Ok((b.bits(u32::from(log2_max_poc_lsb))?, b.flag()?));
    let long_term = (0..count).map(one).collect::<Result<_>>()?;
    Ok((short_term, Some(long_term)))
}

/// Reads a sequence parameter set, NAL header included.
#[expect(clippy::similar_names, reason = "the recommendation's names")]
pub fn sps(nal: &[u8]) -> Result<Sps> {
    let data = rbsp(nal.get(2..).ok_or(MediaError::Truncated("SPS"))?);
    let mut b = Bits::new(&data);
    b.bits(4)?; // sps_video_parameter_set_id
    let sub_layers = b.small(3)?;
    let nesting = b.flag()?;
    // general_profile_space to general_level_idc: 96 bits, byte aligned here.
    let mut profile = [0; 12];
    for byte in &mut profile {
        *byte = b.byte()?;
    }
    sub_layer_levels(&mut b, sub_layers)?;
    let id = b.ue_to(15)?;
    let chroma_format_idc = b.ue_to(3)?;
    let separate_colour_plane = chroma_format_idc == 3 && b.flag()?;
    let chroma = chroma_of(chroma_format_idc)?;
    let coded = (b.ue()?, b.ue()?);
    let [left, right, top, bottom] =
        if b.flag()? { [b.ue()?, b.ue()?, b.ue()?, b.ue()?] } else { [0; 4] };
    let (unit_x, unit_y) = crop_units(chroma);
    let width = cropped(coded.0, unit_x, left, right)?;
    let height = cropped(coded.1, unit_y, top, bottom)?;
    let (luma, bit_depth_chroma) = (depth_of(b.ue()?)?, depth_of(b.ue()?)?);
    let log2_max_poc_lsb = b.ue_to(12)? + 4;
    let (mut max_dec_pic_buffering_minus1, mut max_num_reorder) = (0, 0);
    for _ in if b.flag()? { 0 } else { sub_layers }..=sub_layers {
        max_dec_pic_buffering_minus1 = b.ue_to(15)?;
        max_num_reorder = b.ue_to(15)?;
        b.ue()?; // sps_max_latency_increase_plus1
    }
    let (log2_min_cb_minus3, log2_diff_cb) = (b.ue_to(3)?, b.ue_to(3)?);
    let (log2_min_tb_minus2, log2_diff_tb) = (b.ue_to(3)?, b.ue_to(3)?);
    let (transform_depth_inter, transform_depth_intra) = (b.ue_to(4)?, b.ue_to(4)?);
    let scaling = match b.flag()? {
        true if b.flag()? => Some(scaling::read(&mut b)?),
        true => Some(ScalingLists::DEFAULT),
        false => None,
    };
    let (amp, sample_adaptive_offset) = (b.flag()?, b.flag()?);
    let pcm = if b.flag()? { Some(pcm(&mut b)?) } else { None };
    let (short_term_sets, long_term) = reference_sets(&mut b, log2_max_poc_lsb)?;
    let (temporal_mvp, strong_intra_smoothing) = (b.flag()?, b.flag()?);
    let (color, full_range) =
        if b.flag()? { vui::read(&mut b, sub_layers)? } else { (None, false) };
    let range =
        extension(&mut b, |b| Ok(u16::try_from(b.bits(9)?.reverse_bits() >> 23).unwrap_or(0)))?;
    Ok(Sps {
        info: PictureInfo { width, height, bit_depth: luma, chroma, color, full_range },
        origin: origin(chroma, 1, left, top),
        profile,
        sub_layers: (sub_layers, nesting),
        id,
        chroma_format_idc,
        separate_colour_plane,
        bit_depth_chroma,
        coded,
        log2_max_poc_lsb,
        max_dec_pic_buffering_minus1,
        max_num_reorder,
        log2_min_cb_minus3,
        log2_diff_cb,
        log2_min_tb_minus2,
        log2_diff_tb,
        transform_depth_inter,
        transform_depth_intra,
        scaling,
        amp,
        sample_adaptive_offset,
        pcm,
        short_term_sets,
        long_term,
        temporal_mvp,
        strong_intra_smoothing,
        range: range.unwrap_or(0),
    })
}

/// The rest of `profile_tier_level()`: the levels of the sub-layers.
fn sub_layer_levels(b: &mut Bits<'_>, sub_layers: u8) -> Result<()> {
    let mut present = [(false, false); 8];
    for layer in present.iter_mut().take(usize::from(sub_layers)) {
        *layer = (b.flag()?, b.flag()?);
    }
    if sub_layers > 0 {
        b.skip(2 * 8_usize.saturating_sub(usize::from(sub_layers)))?;
    }
    for (profile, level) in present {
        b.skip(if profile { 88 } else { 0 } + if level { 8 } else { 0 })?;
    }
    Ok(())
}

fn pcm(b: &mut Bits<'_>) -> Result<Pcm> {
    Ok(Pcm {
        luma_depth_minus1: b.small(4)?,
        chroma_depth_minus1: b.small(4)?,
        log2_min_size_minus3: b.ue_to(2)?,
        log2_diff_size: b.ue_to(2)?,
        loop_filter_disabled: b.flag()?,
    })
}

/// The end of both sets: `range` reads the range extension when it is there (module doc).
fn extension<T>(
    b: &mut Bits<'_>,
    range: impl FnOnce(&mut Bits<'_>) -> Result<T>,
) -> Result<Option<T>> {
    if !b.flag()? {
        return Ok(None);
    }
    let has_range = b.flag()?;
    // The multilayer, 3D and screen content extensions.
    if b.bits(3)? != 0 {
        return Err(MediaError::Unsupported("HEVC extension"));
    }
    b.bits(4)?;
    if has_range { range(b).map(Some) } else { Ok(None) }
}

/// Reads a picture parameter set, NAL header included.
pub fn pps(nal: &[u8]) -> Result<Pps> {
    let data = rbsp(nal.get(2..).ok_or(MediaError::Truncated("PPS"))?);
    let mut b = Bits::new(&data);
    let id = b.ue_to(63)?;
    let sps_id = b.ue_to(15)?;
    let (dependent_slices, output_flag_present) = (b.flag()?, b.flag()?);
    let extra_slice_header_bits = b.small(3)?;
    let (sign_data_hiding, cabac_init_present) = (b.flag()?, b.flag()?);
    let num_ref_idx_active_minus1 = [b.ue_to(14)?, b.ue_to(14)?];
    let init_qp_minus26 = b.small_se()?;
    let (constrained_intra_pred, transform_skip) = (b.flag()?, b.flag()?);
    let cu_qp_delta_depth = if b.flag()? { Some(b.ue_to(3)?) } else { None };
    let (cb_qp_offset, cr_qp_offset) = (b.small_se()?, b.small_se()?);
    let slice_chroma_qp_offsets_present = b.flag()?;
    let (weighted_pred, weighted_bipred) = (b.flag()?, b.flag()?);
    let transquant_bypass = b.flag()?;
    let (has_tiles, entropy_coding_sync) = (b.flag()?, b.flag()?);
    let tiles = if has_tiles { Some(tiles(&mut b)?) } else { None };
    let loop_filter_across_slices = b.flag()?;
    let (mut deblocking_override, mut deblocking_disabled) = (false, false);
    let (mut beta_offset_div2, mut tc_offset_div2) = (0, 0);
    if b.flag()? {
        deblocking_override = b.flag()?;
        deblocking_disabled = b.flag()?;
        if !deblocking_disabled {
            (beta_offset_div2, tc_offset_div2) = (b.small_se()?, b.small_se()?);
        }
    }
    let scaling = if b.flag()? { Some(scaling::read(&mut b)?) } else { None };
    let lists_modification_present = b.flag()?;
    let log2_parallel_merge_level_minus2 = b.ue_to(4)?;
    let slice_header_extension_present = b.flag()?;
    let range = extension(&mut b, |b| pps_range(b, transform_skip))?.unwrap_or_default();
    Ok(Pps {
        id,
        sps_id,
        dependent_slices,
        output_flag_present,
        extra_slice_header_bits,
        sign_data_hiding,
        cabac_init_present,
        num_ref_idx_active_minus1,
        init_qp_minus26,
        constrained_intra_pred,
        transform_skip,
        cu_qp_delta_depth,
        cb_qp_offset,
        cr_qp_offset,
        slice_chroma_qp_offsets_present,
        weighted_pred,
        weighted_bipred,
        transquant_bypass,
        entropy_coding_sync,
        tiles,
        loop_filter_across_slices,
        deblocking_override,
        deblocking_disabled,
        beta_offset_div2,
        tc_offset_div2,
        scaling,
        lists_modification_present,
        log2_parallel_merge_level_minus2,
        slice_header_extension_present,
        range,
    })
}

fn tiles(b: &mut Bits<'_>) -> Result<Tiles> {
    let (cols_minus1, rows_minus1) = (b.ue_to(19)?, b.ue_to(21)?);
    let sizes = if b.flag()? {
        None
    } else {
        let mut each = |count: u8| {
            let one = |_| u16::try_from(b.ue()?).map_err(|_| MediaError::Malformed("HEVC tiles"));
            (0..count).map(one).collect::<Result<Vec<u16>>>()
        };
        Some((each(cols_minus1)?, each(rows_minus1)?))
    };
    Ok(Tiles { cols_minus1, rows_minus1, sizes, loop_filter_across: b.flag()? })
}

/// `pps_range_extension()` (7.3.2.3.2).
fn pps_range(b: &mut Bits<'_>, transform_skip: bool) -> Result<PpsRange> {
    let log2_max_transform_skip_size_minus2 = if transform_skip { b.ue_to(3)? } else { 0 };
    let cross_component_prediction = b.flag()?;
    let chroma_qp_offsets = if b.flag()? {
        let (depth, last) = (b.ue_to(3)?, b.ue_to(5)?);
        let mut lists = [[0; 6]; 2];
        for at in 0..=usize::from(last) {
            for list in &mut lists {
                store(list, at, b.small_se()?);
            }
        }
        Some((depth, last, lists))
    } else {
        None
    };
    Ok(PpsRange {
        log2_max_transform_skip_size_minus2,
        cross_component_prediction,
        chroma_qp_offsets,
        log2_sao_offset_scale_luma: b.ue_to(6)?,
        log2_sao_offset_scale_chroma: b.ue_to(6)?,
    })
}

/// Reads the header of a slice segment, NAL header included, as far as this module needs it; `sets`
/// finds the parameter sets of a `slice_pic_parameter_set_id`. A segment that is not the first of
/// its picture comes back as far as its picture order, a dependent one as far as its address.
pub fn slice<'a>(
    nal: &[u8],
    sets: impl Fn(u8) -> Option<(&'a Sps, &'a Pps)>,
) -> Result<SliceHeader> {
    let (kind, _) = unit_type(nal);
    let start = nal.get(2..).ok_or(MediaError::Truncated("slice"))?;
    // The reference picture sets of a slice end far before this.
    let data = rbsp(start.get(..1024).unwrap_or(start));
    let mut b = Bits::new(&data);
    let is_first = b.flag()?;
    if is_irap(kind) {
        b.flag()?; // no_output_of_prior_pics_flag
    }
    let pps_id = b.ue_to(63)?;
    let mut header = SliceHeader {
        is_first,
        pps_id,
        address: 0,
        is_intra: None,
        is_output: true,
        pic_order_cnt_lsb: 0,
        short_term: ShortTermSet::default(),
        short_term_in_slice: None,
        long_term: Vec::new(),
    };
    let (sps, pps) = sets(pps_id).ok_or(MediaError::Malformed("slice without its PPS"))?;
    if !is_first {
        let is_dependent = pps.dependent_slices && b.flag()?;
        header.address = b.bits(address_bits(sps))?;
        if is_dependent {
            return Ok(header);
        }
    }
    b.skip(usize::from(pps.extra_slice_header_bits))?;
    header.is_intra = Some(b.ue_to(2)? == 2);
    if pps.output_flag_present {
        header.is_output = b.flag()?;
    }
    if sps.separate_colour_plane {
        b.bits(2)?; // colour_plane_id
    }
    if is_idr(kind) {
        return Ok(header);
    }
    header.pic_order_cnt_lsb = b.bits(u32::from(sps.log2_max_poc_lsb))?;
    if !is_first {
        return Ok(header);
    }
    let count = sps.short_term_sets.len();
    if b.flag()? {
        let bits = count.max(1).next_power_of_two().ilog2();
        let at = usize::try_from(b.bits(bits)?).unwrap_or(0);
        let set = sps.short_term_sets.get(at);
        header.short_term = *set.ok_or(MediaError::Malformed("reference picture set"))?;
    } else {
        let before = b.position();
        let (set, predicted) = short_term_set(&mut b, &sps.short_term_sets, true)?;
        header.short_term = set;
        let bits = u16::try_from(b.position() - before).unwrap_or(u16::MAX);
        header.short_term_in_slice = Some((predicted, bits));
    }
    if let Some(listed) = &sps.long_term {
        header.long_term = long_term(&mut b, listed, sps.log2_max_poc_lsb)?;
    }
    Ok(header)
}

/// The length of `slice_segment_address`: `Ceil(Log2(PicSizeInCtbsY))`.
fn address_bits(sps: &Sps) -> u32 {
    let block = 1 << (3 + u32::from(sps.log2_min_cb_minus3) + u32::from(sps.log2_diff_cb));
    let blocks = u64::from(sps.coded.0.div_ceil(block)) * u64::from(sps.coded.1.div_ceil(block));
    blocks.next_power_of_two().ilog2()
}

/// The long-term references of a slice header (7.3.6.1).
fn long_term(b: &mut Bits<'_>, listed: &[(u32, bool)], lsb_bits: u8) -> Result<Vec<LongTerm>> {
    let from_set = if listed.is_empty() { 0 } else { b.ue_to(32)? };
    let own = b.ue_to(32)?;
    let index_bits = listed.len().max(1).next_power_of_two().ilog2();
    let mut pictures: Vec<LongTerm> = Vec::new();
    let mut cycle = 0_u32;
    for at in 0..from_set + own {
        let (poc_lsb, is_used) = if at < from_set {
            let index = usize::try_from(b.bits(index_bits)?).unwrap_or(0);
            *listed.get(index).ok_or(MediaError::Malformed("long-term reference"))?
        } else {
            (b.bits(u32::from(lsb_bits))?, b.flag()?)
        };
        // DeltaPocMsbCycleLt adds up within each of the two groups (7-52).
        if at == 0 || at == from_set {
            cycle = 0;
        }
        let msb_cycle = if b.flag()? {
            cycle = cycle.saturating_add(b.ue()?);
            Some(cycle)
        } else {
            None
        };
        pictures.push(LongTerm { poc_lsb, msb_cycle, is_used });
    }
    Ok(pictures)
}
