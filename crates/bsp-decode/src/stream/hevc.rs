//! The HEVC side of `super`: the parameter sets, the picture order (ITU-T H.265, 8.3.1) and the
//! reference picture set (8.3.2) of each picture.

use std::collections::BTreeMap;

use bsp_media::codec::nal::hevc::{self, Pps, PpsRange, ScalingLists, SliceHeader, Sps};
use bsp_media::codec::nal::{annex_b_units, sample_units};
use bsp_media::{FrameData, MediaError, still};

use super::{
    Matrices, Parameters, Picture, Slice, Step, StreamError, Waiting, byte, flags, free_slot,
    range_in, represented, short,
};
use crate::error::Refusal;
use crate::platform::d3d11::dxva::{HevcMatrices, HevcParameters, HevcRangeParameters, Plain};

const VPS: u8 = 32;
const SPS: u8 = 33;
const PPS: u8 = 34;
/// The first `nal_unit_type` that is not a slice.
const NOT_A_SLICE: u8 = 32;
/// No picture (`RefPicList`, `RefPicSetStCurrBefore` and the lists beside it).
const NONE: u8 = 0xff;

pub(crate) struct HevcStream {
    sps: BTreeMap<u8, Sps>,
    pps: BTreeMap<u8, Pps>,
    references: Vec<Reference>,
    waiting: Waiting,
    /// `prevTid0Pic`'s picture order; `None` before the first picture and after a flush.
    previous: Option<i32>,
    /// The stream starts with the last keyframe: what leads it (RASL) refers to what is not there.
    is_led: bool,
    slots: u8,
    status: u32,
}

/// A picture while its slices come in.
struct Open {
    picture: Picture,
    /// Its picture parameter set and the low bits of its picture order.
    key: (u8, u32),
    /// Where its last slice segment starts.
    last: u32,
    /// Whether all slices so far are intra.
    is_intra: bool,
}

impl Open {
    fn whole(self) -> Step {
        let Self { mut picture, is_intra, .. } = self;
        // IntraPicFlag: every slice is.
        let flag = u32::from(is_intra) << 18;
        match &mut picture.parameters {
            Parameters::Hevc(p) => p.picture_flags |= flag,
            Parameters::HevcRange(p) => p.params.picture_flags |= flag,
            Parameters::Av1(_) | Parameters::H264(_) => {}
        }
        Step::Decode(Box::new(picture))
    }
}

/// A picture later ones may refer to.
#[derive(Clone, Copy, Debug)]
struct Reference {
    order: i32,
    slot: u8,
    is_long: bool,
}

/// The pictures the current one uses, by their place among the references: before it, after it, and
/// long-term.
#[derive(Default)]
struct Used {
    before: Vec<i32>,
    after: Vec<i32>,
    long: Vec<i32>,
}

impl HevcStream {
    pub(super) fn new(header: &[u8], is_reordered: bool) -> Result<Self, StreamError> {
        let mut stream = Self {
            sps: BTreeMap::new(),
            pps: BTreeMap::new(),
            references: Vec::new(),
            waiting: Waiting::of(is_reordered),
            previous: None,
            is_led: false,
            slots: 0,
            status: 0,
        };
        for nal in annex_b_units(header) {
            stream.set(nal)?;
        }
        let first = stream.sps.values().next();
        let first = first.ok_or(MediaError::Malformed("HEVC without its parameter sets"))?;
        stream.slots = slots(first);
        Ok(stream)
    }

    pub(super) fn slots(&self) -> u8 {
        self.slots
    }

    pub(super) fn coded_size(&self) -> (u32, u32) {
        self.sps.values().next().map_or((0, 0), |sps| sps.coded)
    }

    pub(super) fn origin(&self) -> (u32, u32) {
        self.sps.values().next().map_or((0, 0), |sps| sps.origin)
    }

    pub(super) fn flush(&mut self) {
        self.references.clear();
        self.waiting = Waiting::of(self.waiting.is_reordered);
        self.previous = None;
    }

    /// Keeps a parameter set; anything else is passed over.
    fn set(&mut self, nal: &[u8]) -> Result<(), StreamError> {
        match hevc::unit_type(nal).0 {
            SPS => {
                let sps = hevc::sps(nal)?;
                check(&sps)?;
                let shape = |sps: &Sps| {
                    let info = &sps.info;
                    let size = (sps.coded, info.width, info.height, sps.origin);
                    (size, info.chroma, info.bit_depth, still::matrix(info.color), info.full_range)
                };
                let is_other =
                    self.sps.values().next().is_some_and(|old| shape(old) != shape(&sps));
                if is_other || (self.slots > 0 && slots(&sps) > self.slots) {
                    return Err(Refusal::Changes.into());
                }
                self.sps.insert(sps.id, sps);
            }
            PPS => {
                let pps = hevc::pps(nal)?;
                self.pps.insert(pps.id, pps);
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn read(&mut self, data: &FrameData) -> Result<Vec<Step>, StreamError> {
        let mut steps = Vec::new();
        for (sample, frame) in data.samples() {
            let sample = data.bytes().get(sample).unwrap_or_default();
            steps.push(self.picture(data.bytes(), sample, frame)?);
        }
        steps.push(self.waiting.show(data.frame())?);
        Ok(steps)
    }

    /// The one picture of `sample`, a part of `data`, which is `frame` in the file.
    fn picture(&mut self, data: &[u8], sample: &[u8], frame: usize) -> Result<Step, StreamError> {
        let mut open: Option<Open> = None;
        for nal in sample_units(sample) {
            let nal = nal?;
            let (kind, layer) = hevc::unit_type(nal);
            if (VPS..=PPS).contains(&kind) {
                self.set(nal)?;
            }
            if kind >= NOT_A_SLICE {
                continue;
            }
            let slice = Slice { bytes: range_in(data, nal), tile: (0, 0) };
            let header = hevc::slice(nal, |id| self.sets(id))?;
            let key = (header.pps_id, header.pic_order_cnt_lsb);
            match &mut open {
                // A dependent segment names the parameter set alone.
                Some(open)
                    if header.address > open.last
                        && (key == open.key
                            || header.is_intra.is_none() && key.0 == open.key.0) =>
                {
                    open.picture.slices.push(slice);
                    open.last = header.address;
                    open.is_intra &= header.is_intra.unwrap_or(true);
                }
                None if header.is_first => {
                    let picture = self.begin((kind, layer), frame, &header, slice)?;
                    let is_intra = header.is_intra.unwrap_or(false);
                    open = Some(Open { picture, key, last: 0, is_intra });
                }
                _ => return Err(MediaError::Malformed("HEVC slice of another picture").into()),
            }
        }
        let open = open.ok_or(MediaError::Malformed("HEVC sample without a picture"))?;
        Ok(open.whole())
    }

    fn sets(&self, id: u8) -> Option<(&Sps, &Pps)> {
        let pps = self.pps.get(&id)?;
        Some((self.sps.get(&pps.sps_id)?, pps))
    }

    /// The picture that starts with `header`, `frame` in the file; it is a reference from then on.
    fn begin(
        &mut self,
        (kind, layer): (u8, u8),
        frame: usize,
        header: &SliceHeader,
        slice: Slice,
    ) -> Result<Picture, StreamError> {
        let missing = || MediaError::Malformed("HEVC slice without its parameter sets");
        let (sps, pps) = self.sets(header.pps_id).ok_or(missing())?;
        if !header.is_output {
            return Err(Refusal::Order.into());
        }
        let is_plain = is_plain(sps);
        if is_plain && (sps.range != 0 || pps.range != PpsRange::default()) {
            // The card's plain profiles know none of the range extension's tools.
            return Err(Refusal::Kind.into());
        }
        let irap = hevc::is_irap(kind);
        // NoRaslOutputFlag: an IDR, a BLA, or the first picture after the open or a flush.
        let fresh = irap && (kind < 21 || self.previous.is_none());
        if self.previous.is_none() && !irap {
            let why = "HEVC stream that starts without a keyframe";
            return Err(MediaError::Malformed(why).into());
        }
        if matches!(kind, 8 | 9) && self.is_led {
            let why = "HEVC picture that needs those before the keyframe it leads";
            return Err(MediaError::Malformed(why).into());
        }
        let order = picture_order(
            header.pic_order_cnt_lsb,
            sps.log2_max_poc_lsb,
            if fresh { None } else { self.previous },
        );
        let mut references = if fresh { Vec::new() } else { self.references.clone() };
        let used = if hevc::is_idr(kind) {
            references.clear();
            Used::default()
        } else {
            keep(&mut references, header, order, 1 << sps.log2_max_poc_lsb)?
        };
        if fresh {
            self.waiting.restart();
        }
        if irap {
            self.is_led = fresh;
        }
        let (sps, pps) = self.sets(header.pps_id).ok_or(missing())?;
        let kept = references.iter().map(|reference| reference.slot);
        let slot = free_slot(self.slots, kept.chain(self.waiting.slots()))?;
        let status = self.status.wrapping_add(1).max(1);
        let mut p = sets(sps, pps);
        p.curr_pic = slot;
        p.curr_pic_order_cnt = order;
        if let Some((pictures, bits)) = header.short_term_in_slice {
            (p.num_delta_pocs_of_ref_rps, p.num_bits_for_short_term_set) = (pictures, bits);
        }
        p.picture_flags |= flags(&[irap, hevc::is_idr(kind)]) << 16;
        name_references(&mut p, &references, &used);
        p.status_report_feedback_number = status;
        let parameters =
            if is_plain { Parameters::Hevc(p) } else { Parameters::HevcRange(range(p, sps, pps)) };
        let lists = sps.scaling.as_ref().map(|lists| pps.scaling.as_ref().unwrap_or(lists));
        let matrices = lists.map(|lists| Matrices::Hevc(matrices(lists)));
        // prevTid0Pic leaves out the pictures of higher layers and those no other one of their
        // layer refers to: the even types below RSV_VCL_R15, and RADL and RASL (6 to 9).
        let counts = layer == 0 && !(6..=9).contains(&kind) && (kind > 14 || kind % 2 == 1);
        if counts || self.previous.is_none() {
            self.previous = Some(order);
        }
        references.push(Reference { order, slot, is_long: false });
        self.waiting.put(frame, order, slot);
        self.references = references;
        self.status = status;
        Ok(Picture { parameters, matrices, slices: vec![slice], slot })
    }
}

/// The pictures `sps` asks for; the one that is decoded is among them (7.4.3.2.1).
fn slots(sps: &Sps) -> u8 {
    (sps.max_dec_pic_buffering_minus1 + 1).max(2)
}

/// Whether the parameters of a picture can say all that `sps` asks for (`super`, module doc).
fn check(sps: &Sps) -> Result<(), Refusal> {
    represented(sps.info.chroma, (sps.info.bit_depth, sps.bit_depth_chroma))?;
    if sps.separate_colour_plane { Err(Refusal::Kind) } else { Ok(()) }
}

/// Whether the pictures are those of the profiles Main and Main 10.
fn is_plain(sps: &Sps) -> bool {
    sps.chroma_format_idc == 1 && sps.info.bit_depth <= 10
}

/// `PicOrderCntVal` (8.3.1) from its low bits; `previous` is that of `prevTid0Pic`, `None` for a
/// picture the count starts again with.
fn picture_order(lsb: u32, bits: u8, previous: Option<i32>) -> i32 {
    let lsb = i32::try_from(lsb).unwrap_or(0);
    let Some(previous) = previous else { return lsb };
    let cycle = 1 << bits;
    let (previous_lsb, msb) = (previous & (cycle - 1), previous & !(cycle - 1));
    let msb = if lsb < previous_lsb && previous_lsb - lsb >= cycle / 2 {
        msb.wrapping_add(cycle)
    } else if lsb > previous_lsb && lsb - previous_lsb > cycle / 2 {
        msb.wrapping_sub(cycle)
    } else {
        msb
    };
    msb.wrapping_add(lsb)
}

/// The reference picture set (8.3.2): drops the references the slice does not name, marks the
/// long-term ones and says which of the rest the picture uses. One it uses has to be there.
fn keep(
    references: &mut Vec<Reference>,
    header: &SliceHeader,
    order: i32,
    cycle: i32,
) -> Result<Used, MediaError> {
    let missing = || MediaError::Malformed("HEVC picture without its reference");
    let mut used = Used::default();
    let mut kept: Vec<Reference> = Vec::new();
    for long in &header.long_term {
        let lsb = i32::try_from(long.poc_lsb).unwrap_or(0);
        let whole = long.msb_cycle.map(|count| {
            let back = i32::try_from(count).unwrap_or(0).wrapping_mul(cycle);
            order.wrapping_sub(back).wrapping_sub(order & (cycle - 1)).wrapping_add(lsb)
        });
        let found = references.iter().find(|reference| match whole {
            Some(whole) => reference.order == whole,
            None => reference.order & (cycle - 1) == lsb,
        });
        match found {
            Some(found) => {
                if long.is_used {
                    used.long.push(found.order);
                }
                kept.push(Reference { is_long: true, ..*found });
            }
            None if long.is_used => return Err(missing()),
            None => {}
        }
    }
    let set = &header.short_term;
    let lists = [(set.before(), &mut used.before), (set.after(), &mut used.after)];
    for (named, list) in lists {
        for (distance, is_used) in named {
            let wanted = order.wrapping_add(*distance);
            let found = references.iter().find(|r| !r.is_long && r.order == wanted);
            match found {
                Some(found) => {
                    if *is_used {
                        list.push(found.order);
                    }
                    kept.push(*found);
                }
                None if *is_used => return Err(missing()),
                None => {}
            }
        }
    }
    *references = kept;
    Ok(used)
}

/// `RefPicList`, `PicOrderCntValList` and the three lists of the references in use.
fn name_references(p: &mut HevcParameters, references: &[Reference], used: &Used) {
    let mut pictures = [NONE; 15];
    let mut orders = [0; 15];
    for ((picture, order), reference) in pictures.iter_mut().zip(&mut orders).zip(references) {
        *picture = reference.slot | u8::from(reference.is_long) << 7;
        *order = reference.order;
    }
    let list = |used: &[i32]| {
        let mut places = [NONE; 8];
        for (place, order) in places.iter_mut().zip(used) {
            let at = references.iter().position(|reference| reference.order == *order);
            *place = at.map_or(NONE, byte);
        }
        places
    };
    p.st_curr_before = list(&used.before);
    p.st_curr_after = list(&used.after);
    p.lt_curr = list(&used.long);
    (p.ref_pics, p.pic_order_cnts) = (pictures, orders);
}

/// What the parameter sets alone say.
fn sets(sps: &Sps, pps: &Pps) -> HevcParameters {
    let mut p = HevcParameters::zeroed();
    let min_block = 3 + u32::from(sps.log2_min_cb_minus3);
    p.pic_width_in_min_cbs = short(sps.coded.0 >> min_block);
    p.pic_height_in_min_cbs = short(sps.coded.1 >> min_block);
    p.format_flags = u16::from(sps.chroma_format_idc)
        | u16::from(sps.separate_colour_plane) << 2
        | u16::from(sps.info.bit_depth - 8) << 3
        | u16::from(sps.bit_depth_chroma - 8) << 6
        | u16::from(sps.log2_max_poc_lsb - 4) << 9;
    p.max_dec_pic_buffering_minus1 = sps.max_dec_pic_buffering_minus1;
    (p.log2_min_cb_minus3, p.log2_diff_cb) = (sps.log2_min_cb_minus3, sps.log2_diff_cb);
    (p.log2_min_tb_minus2, p.log2_diff_tb) = (sps.log2_min_tb_minus2, sps.log2_diff_tb);
    p.transform_depth_inter = sps.transform_depth_inter;
    p.transform_depth_intra = sps.transform_depth_intra;
    p.num_short_term_sets = byte(sps.short_term_sets.len());
    p.num_long_term_pics_sps = sps.long_term.as_ref().map_or(0, |pictures| byte(pictures.len()));
    [p.num_ref_idx_l0_minus1, p.num_ref_idx_l1_minus1] = pps.num_ref_idx_active_minus1;
    p.init_qp_minus26 = pps.init_qp_minus26;
    p.coding_tool_flags = coding_tools(sps, pps);
    p.picture_flags = picture_settings(pps);
    (p.cb_qp_offset, p.cr_qp_offset) = (pps.cb_qp_offset, pps.cr_qp_offset);
    if let Some(tiles) = &pps.tiles {
        p.num_tile_columns_minus1 = tiles.cols_minus1;
        p.num_tile_rows_minus1 = tiles.rows_minus1;
        if let Some((widths, heights)) = &tiles.sizes {
            let size = |sizes: &[u16], at: usize| sizes.get(at).copied().unwrap_or(0);
            p.column_width_minus1 = std::array::from_fn(|at| size(widths, at));
            p.row_height_minus1 = std::array::from_fn(|at| size(heights, at));
        }
    }
    p.diff_cu_qp_delta_depth = pps.cu_qp_delta_depth.unwrap_or(0);
    (p.beta_offset_div2, p.tc_offset_div2) = (pps.beta_offset_div2, pps.tc_offset_div2);
    p.log2_parallel_merge_level_minus2 = pps.log2_parallel_merge_level_minus2;
    p
}

/// `dwCodingParamToolFlags`.
fn coding_tools(sps: &Sps, pps: &Pps) -> u32 {
    let pcm = sps.pcm.as_ref();
    let low = flags(&[sps.scaling.is_some(), sps.amp, sps.sample_adaptive_offset, pcm.is_some()]);
    let block = pcm.map_or(0, |pcm| {
        u32::from(pcm.luma_depth_minus1)
            | u32::from(pcm.chroma_depth_minus1) << 4
            | u32::from(pcm.log2_min_size_minus3) << 8
            | u32::from(pcm.log2_diff_size) << 10
    });
    let middle = flags(&[
        pcm.is_some_and(|pcm| pcm.loop_filter_disabled),
        sps.long_term.is_some(),
        sps.temporal_mvp,
        sps.strong_intra_smoothing,
        pps.dependent_slices,
        pps.output_flag_present,
    ]);
    let high = flags(&[pps.sign_data_hiding, pps.cabac_init_present]);
    low | block << 4 | middle << 16 | u32::from(pps.extra_slice_header_bits) << 22 | high << 25
}

/// `dwCodingSettingPicturePropertyFlags` without the three bits of the picture itself.
fn picture_settings(pps: &Pps) -> u32 {
    let tiles = pps.tiles.as_ref();
    flags(&[
        pps.constrained_intra_pred,
        pps.transform_skip,
        pps.cu_qp_delta_depth.is_some(),
        pps.slice_chroma_qp_offsets_present,
        pps.weighted_pred,
        pps.weighted_bipred,
        pps.transquant_bypass,
        tiles.is_some(),
        pps.entropy_coding_sync,
        tiles.is_some_and(|tiles| tiles.sizes.is_none()),
        tiles.is_some_and(|tiles| tiles.loop_filter_across),
        pps.loop_filter_across_slices,
        pps.deblocking_override,
        pps.deblocking_disabled,
        pps.lists_modification_present,
        pps.slice_header_extension_present,
    ])
}

fn range(params: HevcParameters, sps: &Sps, pps: &Pps) -> HevcRangeParameters {
    let mut p = HevcRangeParameters::zeroed();
    p.params = params;
    // The syntax has high_precision_offsets_enabled_flag before
    // persistent_rice_adaptation_enabled_flag (bits 6 and 7), the driver's structure after it.
    let swapped = (sps.range & 0x40) << 1 | (sps.range & 0x80) >> 1;
    p.range_flags = (sps.range & !0xc0)
        | swapped
        | u16::from(pps.range.cross_component_prediction) << 9
        | u16::from(pps.range.chroma_qp_offsets.is_some()) << 10;
    if let Some((depth, last, [cb, cr])) = pps.range.chroma_qp_offsets {
        p.diff_cu_chroma_qp_offset_depth = depth;
        p.chroma_qp_offset_list_len_minus1 = last;
        (p.cb_qp_offset_list, p.cr_qp_offset_list) = (cb, cr);
    }
    p.log2_sao_offset_scale_luma = pps.range.log2_sao_offset_scale_luma;
    p.log2_sao_offset_scale_chroma = pps.range.log2_sao_offset_scale_chroma;
    p.log2_max_transform_skip_size_minus2 = pps.range.log2_max_transform_skip_size_minus2;
    p
}

fn matrices(lists: &ScalingLists) -> HevcMatrices {
    let ScalingLists { four, eight, sixteen, thirty_two, sixteen_dc, thirty_two_dc } = *lists;
    HevcMatrices { four, eight, sixteen, thirty_two, sixteen_dc, thirty_two_dc }
}
