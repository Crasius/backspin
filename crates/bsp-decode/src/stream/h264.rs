//! The H.264 side of `super`: the parameter sets, the picture order (ITU-T H.264, 8.2.1) and the
//! marking of the reference pictures (8.2.5), for streams of whole frames.

use std::collections::BTreeMap;

use bsp_media::MediaError;
use bsp_media::codec::nal::h264::{self, Marking, PictureOrder, Pps, References, SliceHeader, Sps};
use bsp_media::codec::nal::{annex_b_units, sample_units};

use super::{
    Matrices, Parameters, Picture, Slice, Step, StreamError, flags, free_slot, range_in,
    represented, short,
};
use crate::error::Refusal;
use crate::platform::d3d11::dxva::{H264Matrices, H264Parameters, Plain};

const SLICE: u8 = 1;
const IDR_SLICE: u8 = 5;
const SPS: u8 = 7;
const PPS: u8 = 8;
/// No picture (`RefFrameList`).
const NONE: u8 = 0xff;

pub(crate) struct H264Stream {
    sps: BTreeMap<u8, Sps>,
    pps: BTreeMap<u8, Pps>,
    references: Vec<Reference>,
    order: Order,
    slots: u8,
    status: u32,
}

/// A frame later ones may refer to.
#[derive(Clone, Copy, Debug)]
struct Reference {
    frame_num: u32,
    /// `TopFieldOrderCnt` and `BottomFieldOrderCnt`.
    orders: [i32; 2],
    slot: u8,
    /// `LongTermFrameIdx`.
    long: Option<u32>,
}

/// What the picture order and the frame numbers of the next picture start from.
#[derive(Clone, Copy, Debug, Default)]
struct Order {
    /// A picture was decoded since the open or the last flush.
    started: bool,
    /// `PrevRefFrameNum`.
    reference_frame_num: u32,
    /// `prevFrameNum` and `prevFrameNumOffset`.
    frame_num: u32,
    frame_num_offset: i32,
    /// `prevPicOrderCntMsb` and `prevPicOrderCntLsb`.
    msb: i32,
    lsb: i32,
}

/// The order of one picture.
#[derive(Clone, Copy, Debug)]
struct Counts {
    orders: [i32; 2],
    msb: i32,
    frame_num_offset: i32,
}

impl H264Stream {
    pub(super) fn new(header: &[u8]) -> Result<Self, StreamError> {
        let mut stream = Self {
            sps: BTreeMap::new(),
            pps: BTreeMap::new(),
            references: Vec::new(),
            order: Order::default(),
            slots: 0,
            status: 0,
        };
        for nal in annex_b_units(header) {
            stream.set(nal)?;
        }
        let first = stream.sps.values().next();
        let first = first.ok_or(MediaError::Malformed("H.264 without its parameter sets"))?;
        stream.slots = slots(first);
        Ok(stream)
    }

    pub(super) fn slots(&self) -> u8 {
        self.slots
    }

    pub(super) fn coded_size(&self) -> (u32, u32) {
        let size = |sps: &Sps| (u32::from(sps.width_mbs) * 16, u32::from(sps.height_mbs) * 16);
        self.sps.values().next().map_or((0, 0), size)
    }

    pub(super) fn flush(&mut self) {
        self.references.clear();
        self.order = Order::default();
    }

    /// Keeps a parameter set; anything else is passed over.
    fn set(&mut self, nal: &[u8]) -> Result<(), StreamError> {
        match nal.first().map(|first| first & 0x1f) {
            Some(SPS) => {
                let sps = h264::sps(nal)?;
                check(&sps)?;
                let shape = |sps: &Sps| {
                    let info = &sps.info;
                    (
                        sps.width_mbs,
                        sps.height_mbs,
                        info.width,
                        info.height,
                        info.chroma,
                        info.bit_depth,
                    )
                };
                let is_other =
                    self.sps.values().next().is_some_and(|old| shape(old) != shape(&sps));
                if is_other || (self.slots > 0 && slots(&sps) > self.slots) {
                    return Err(Refusal::Changes.into());
                }
                self.sps.insert(sps.id, sps);
            }
            Some(PPS) => {
                let pps = h264::pps(nal, |id| self.sps.get(&id))?;
                self.pps.insert(pps.id, pps);
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn read(&mut self, sample: &[u8]) -> Result<Vec<Step>, StreamError> {
        let mut picture: Option<(Picture, SliceHeader, u8)> = None;
        for nal in sample_units(sample) {
            let nal = nal?;
            match nal.first().map(|first| first & 0x1f) {
                Some(SLICE | IDR_SLICE) => {}
                Some(2..=4) => {
                    return Err(MediaError::Unsupported("H.264 data partitions").into());
                }
                _ => {
                    self.set(nal)?;
                    continue;
                }
            }
            let slice = Slice { bytes: range_in(sample, nal), tile: (0, 0) };
            let (sps, pps) = self.sets(h264::slice_pps_id(nal)?)?;
            let (header, sequence) = (h264::slice(nal, sps, pps)?, sps.id);
            match &mut picture {
                Some((picture, last, own))
                    if *own == sequence && is_same_picture(last, &header) =>
                {
                    if let Parameters::H264(p) = &mut picture.parameters
                        && !header.is_intra
                    {
                        // IntraPicFlag: only while every slice is.
                        p.bit_fields &= !(1 << 15);
                    }
                    picture.slices.push(slice);
                    *last = header;
                }
                None if header.first_mb == 0 => {
                    picture = Some((self.begin(&header, slice)?, header, sequence));
                }
                _ => {
                    return Err(
                        MediaError::Malformed("H.264 sample of more than one picture").into()
                    );
                }
            }
        }
        let missing = MediaError::Malformed("H.264 sample without a picture");
        let (picture, ..) = picture.ok_or(missing)?;
        let slot = picture.slot;
        Ok(vec![Step::Decode(Box::new(picture)), Step::Show(slot)])
    }

    fn sets(&self, id: u8) -> Result<(&Sps, &Pps), MediaError> {
        let pps = self.pps.get(&id);
        let both = pps.and_then(|pps| Some((self.sps.get(&pps.sps_id)?, pps)));
        both.ok_or(MediaError::Malformed("H.264 slice without its parameter sets"))
    }

    /// The picture that starts with `header`, and what it leaves for the next one.
    fn begin(&mut self, header: &SliceHeader, slice: Slice) -> Result<Picture, StreamError> {
        let (sps, pps) = self.sets(header.pps_id)?;
        let max_frame_num = 1 << sps.log2_max_frame_num;
        if !header.is_idr {
            if !self.order.started {
                let why = "H.264 stream that starts without a keyframe";
                return Err(MediaError::Malformed(why).into());
            }
            let last = self.order.reference_frame_num;
            if header.frame_num != last && header.frame_num != (last + 1) % max_frame_num {
                if sps.gaps_in_frame_num {
                    return Err(Refusal::Gaps.into());
                }
                return Err(MediaError::Malformed("H.264 frame number after a lost frame").into());
            }
        }
        // A copy: a picture that fails leaves the stream's own references as they are.
        let mut references = if header.is_idr { Vec::new() } else { self.references.clone() };
        let slot = free_slot(self.slots, references.iter().map(|reference| reference.slot));
        let counts = self.counts(header, sps);
        let status = self.status.wrapping_add(1).max(1);
        let slot = slot?;
        let mut p = sets(sps, pps);
        p.curr_pic = slot;
        p.curr_field_order_cnt = counts.orders;
        p.frame_num = short(header.frame_num);
        p.bit_fields |= u16::from(header.is_reference) << 6 | u16::from(header.is_intra) << 15;
        p.status_report_feedback_number = status;
        name_references(&mut p, &references);
        let matrices = H264Matrices { four: pps.lists.four, eight: pps.lists.eight };
        let mut order = Order {
            started: true,
            frame_num: header.frame_num,
            frame_num_offset: counts.frame_num_offset,
            ..self.order
        };
        if header.is_reference {
            let mut own =
                Reference { frame_num: header.frame_num, orders: counts.orders, slot, long: None };
            let limit = usize::from(sps.max_num_ref_frames.max(1));
            let is_cleared = mark(&mut references, &mut own, header, (limit, max_frame_num))?;
            order.reference_frame_num = own.frame_num;
            (order.msb, order.lsb) =
                (counts.msb, i32::try_from(header.pic_order_cnt_lsb).unwrap_or(0));
            if is_cleared {
                // memory_management_control_operation 5 (8.2.1): as after an IDR picture.
                (order.msb, order.lsb) = (0, own.orders[0]);
                (order.frame_num, order.frame_num_offset) = (0, 0);
            }
            references.push(own);
        }
        self.references = references;
        self.order = order;
        self.status = status;
        let parameters = Parameters::H264(p);
        Ok(Picture {
            parameters,
            matrices: Some(Matrices::H264(matrices)),
            slices: vec![slice],
            slot,
        })
    }

    /// The picture order count (8.2.1).
    fn counts(&self, header: &SliceHeader, sps: &Sps) -> Counts {
        let last = &self.order;
        let max_frame_num = 1_i32 << sps.log2_max_frame_num;
        let frame_num = i32::try_from(header.frame_num).unwrap_or(0);
        let frame_num_offset = if header.is_idr {
            0
        } else if last.frame_num > header.frame_num {
            last.frame_num_offset.wrapping_add(max_frame_num)
        } else {
            last.frame_num_offset
        };
        let numbered = frame_num_offset.wrapping_add(frame_num);
        let whole = |orders| Counts { orders, msb: 0, frame_num_offset };
        match &sps.order {
            PictureOrder::Lsb { log2_max } => {
                let (high, low) = if header.is_idr { (0, 0) } else { (last.msb, last.lsb) };
                let lsb = i32::try_from(header.pic_order_cnt_lsb).unwrap_or(0);
                let cycle = 1 << log2_max;
                let msb = if lsb < low && low - lsb >= cycle / 2 {
                    high.wrapping_add(cycle)
                } else if lsb > low && lsb - low > cycle / 2 {
                    high.wrapping_sub(cycle)
                } else {
                    high
                };
                let top = msb.wrapping_add(lsb);
                let bottom = top.wrapping_add(header.delta_pic_order_cnt_bottom);
                Counts { orders: [top, bottom], msb, frame_num_offset }
            }
            PictureOrder::Cycle { non_reference, top_to_bottom, offsets, .. } => {
                let mut expected = 0_i32;
                let length = i32::try_from(offsets.len()).unwrap_or(0);
                let place = numbered - i32::from(!header.is_reference);
                if length > 0 && place > 0 {
                    let sum =
                        |offsets: &[i32]| offsets.iter().fold(0_i32, |a, b| a.wrapping_add(*b));
                    let within = usize::try_from((place - 1) % length).unwrap_or(0);
                    expected = sum(offsets).wrapping_mul((place - 1) / length);
                    expected =
                        expected.wrapping_add(sum(offsets.get(..=within).unwrap_or(offsets)));
                }
                if !header.is_reference {
                    expected = expected.wrapping_add(*non_reference);
                }
                let [first, second] = header.delta_pic_order_cnt;
                let top = expected.wrapping_add(first);
                whole([top, top.wrapping_add(*top_to_bottom).wrapping_add(second)])
            }
            PictureOrder::Decoding => {
                let twice = numbered.wrapping_mul(2) - i32::from(!header.is_reference);
                whole(if header.is_idr { [0; 2] } else { [twice; 2] })
            }
        }
    }
}

/// The pictures `sps` asks for: its references and the one that is decoded.
fn slots(sps: &Sps) -> u8 {
    sps.max_num_ref_frames.max(1) + 1
}

/// Whether two slices belong to one picture (7.4.1.2.4), read with the same sequence.
fn is_same_picture(first: &SliceHeader, next: &SliceHeader) -> bool {
    let key = |header: &SliceHeader| {
        let SliceHeader { frame_num, is_idr, is_reference, .. } = *header;
        let orders = (header.pic_order_cnt_lsb, header.delta_pic_order_cnt_bottom);
        (frame_num, is_idr, is_reference, orders, header.delta_pic_order_cnt)
    };
    key(first) == key(next) && next.first_mb > first.first_mb
}

/// Whether the parameters of a picture can say all that `sps` asks for (`super`, module doc).
fn check(sps: &Sps) -> Result<(), Refusal> {
    represented(sps.info.chroma, (sps.info.bit_depth, sps.bit_depth_chroma))?;
    if !sps.frame_mbs_only || sps.transform_bypass || sps.separate_colour_plane {
        return Err(Refusal::Kind);
    }
    if sps.origin == (0, 0) { Ok(()) } else { Err(Refusal::Crop) }
}

/// The decoded reference picture marking (8.2.5) with the picture `own` and its `header`; `true`
/// when it cleared every reference and counter (operation 5).
fn mark(
    references: &mut Vec<Reference>,
    own: &mut Reference,
    header: &SliceHeader,
    (limit, max_frame_num): (usize, u32),
) -> Result<bool, MediaError> {
    // PicNum: a frame number above the current one is from the cycle before.
    let current = i64::from(own.frame_num);
    let number = |reference: &Reference| {
        let number = i64::from(reference.frame_num);
        if number > current { number - i64::from(max_frame_num) } else { number }
    };
    let mut is_cleared = false;
    match &header.references {
        References::Idr { long } => own.long = long.then_some(0),
        References::Sliding => {
            if references.len() >= limit {
                let short = references.iter().enumerate().filter(|(_, r)| r.long.is_none());
                let oldest = short.min_by_key(|(_, r)| number(r)).map(|(at, _)| at);
                let oldest = oldest.ok_or(MediaError::Malformed("H.264 references"))?;
                references.remove(oldest);
            }
        }
        References::Marked(commands) => {
            for command in commands {
                match *command {
                    Marking::DropShort(back) => {
                        let gone = current - i64::from(back) - 1;
                        references.retain(|r| r.long.is_some() || number(r) != gone);
                    }
                    Marking::DropLong(gone) => references.retain(|r| r.long != Some(gone)),
                    Marking::MakeLong(back, index) => {
                        references.retain(|r| r.long != Some(index));
                        let moved = current - i64::from(back) - 1;
                        let found =
                            references.iter_mut().find(|r| r.long.is_none() && number(r) == moved);
                        if let Some(found) = found {
                            found.long = Some(index);
                        }
                    }
                    Marking::LimitLong(count) => {
                        references.retain(|r| r.long.is_none_or(|index| index < count));
                    }
                    Marking::Clear => {
                        references.clear();
                        let first = own.orders[0].min(own.orders[1]);
                        own.orders = own.orders.map(|order| order.wrapping_sub(first));
                        own.frame_num = 0;
                        is_cleared = true;
                    }
                    Marking::KeepLong(index) => {
                        references.retain(|r| r.long != Some(index));
                        own.long = Some(index);
                    }
                }
            }
        }
    }
    if references.len() >= limit {
        return Err(MediaError::Malformed("H.264 references"));
    }
    Ok(is_cleared)
}

/// `RefFrameList` and the lists beside it: the short-term references, then the long-term ones.
fn name_references(p: &mut H264Parameters, references: &[Reference]) {
    let mut frames = [NONE; 16];
    let mut counts = [[0; 2]; 16];
    let mut numbers = [0; 16];
    let short_first = references.iter().filter(|r| r.long.is_none());
    let ordered = short_first.chain(references.iter().filter(|r| r.long.is_some()));
    let places = frames.iter_mut().zip(&mut counts).zip(&mut numbers);
    for (((frame, count), frame_num), reference) in places.zip(ordered) {
        *frame = reference.slot | u8::from(reference.long.is_some()) << 7;
        *count = reference.orders;
        *frame_num = short(reference.long.unwrap_or(reference.frame_num));
    }
    // Both fields of every frame in the list.
    let named = u32::try_from(references.len().min(16)).unwrap_or(0);
    p.used_for_reference_flags = u32::MAX.checked_shr(32 - 2 * named).unwrap_or(0);
    (p.ref_frames, p.field_order_cnts, p.frame_nums) = (frames, counts, numbers);
}

/// What the parameter sets alone say.
fn sets(sps: &Sps, pps: &Pps) -> H264Parameters {
    let mut p = H264Parameters::zeroed();
    p.width_mbs_minus1 = sps.width_mbs.saturating_sub(1);
    p.height_mbs_minus1 = sps.height_mbs.saturating_sub(1);
    p.num_ref_frames = sps.max_num_ref_frames;
    let level = sps.profile[2];
    let upper = flags(&[
        // MbsConsecutiveFlag, frame_mbs_only_flag, transform_8x8_mode_flag and
        // MinLumaBipredSize8x8Flag, which level 3.1 and those above it set.
        true,
        sps.frame_mbs_only,
        pps.transform_8x8_mode,
        level >= 31,
    ]);
    p.bit_fields = u16::from(sps.chroma_format_idc) << 4
        | u16::from(pps.constrained_intra_pred) << 7
        | u16::from(pps.weighted_pred) << 8
        | u16::from(pps.weighted_bipred_idc) << 9
        | short(upper) << 11;
    p.bit_depth_luma_minus8 = sps.info.bit_depth - 8;
    p.bit_depth_chroma_minus8 = sps.bit_depth_chroma - 8;
    // The scaling lists come in zigzag order (`Reserved16Bits` 3, the DXVA specification of H.264).
    p.reserved_16 = 3;
    p.pic_init_qs_minus26 = pps.init_qs_minus26;
    [p.chroma_qp_index_offset, p.second_chroma_qp_index_offset] = pps.chroma_qp_index_offsets;
    p.continuation_flag = 1;
    p.pic_init_qp_minus26 = pps.init_qp_minus26;
    [p.num_ref_idx_l0_minus1, p.num_ref_idx_l1_minus1] = pps.num_ref_idx_active_minus1;
    p.log2_max_frame_num_minus4 = sps.log2_max_frame_num - 4;
    match sps.order {
        PictureOrder::Lsb { log2_max } => p.log2_max_poc_lsb_minus4 = log2_max - 4,
        PictureOrder::Cycle { always_zero, .. } => {
            p.pic_order_cnt_type = 1;
            p.delta_pic_order_always_zero_flag = u8::from(always_zero);
        }
        PictureOrder::Decoding => p.pic_order_cnt_type = 2,
    }
    p.direct_8x8_inference_flag = u8::from(sps.direct_8x8_inference);
    p.entropy_coding_mode_flag = u8::from(pps.entropy_coding_mode);
    p.pic_order_present_flag = u8::from(pps.bottom_order_present);
    p.deblocking_filter_control_present_flag = u8::from(pps.deblocking_control_present);
    p.redundant_pic_cnt_present_flag = u8::from(pps.redundant_pic_cnt_present);
    p
}
