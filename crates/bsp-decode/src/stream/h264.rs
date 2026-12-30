//! The H.264 side of `super`: the parameter sets, the picture order (ITU-T H.264, 8.2.1) and the
//! marking of the reference pictures (8.2.5), for streams of whole frames.
//!
//! - **A start that is no IDR picture** (an open group, `x264 --open-gop`): the pictures that lead it
//!   were left out, and the frame numbers go on behind them. So a gap in the numbers is no loss up to the
//!   first picture that is shown behind the start, and up to the next IDR picture one that is shown before
//!   it is an error: it needs the group before.
//! - **Frames that were left out** (8.2.5.2, `gaps_in_frame_num`): each takes its place among the references,
//!   marked as one that does not exist. No picture refers to it, but the others keep their numbers.

use std::collections::BTreeMap;

use bsp_media::codec::nal::h264::{self, Marking, PictureOrder, Pps, References, SliceHeader, Sps};
use bsp_media::codec::nal::{annex_b_units, sample_units};
use bsp_media::{FrameData, MediaError, still};

use super::{
    Matrices, Parameters, Picture, Slice, Step, StreamError, Waiting, flags, free_slot, range_in,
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
    waiting: Waiting,
    order: Order,
    slots: u8,
    status: u32,
}

/// A picture while its slices come in.
struct Open {
    picture: Picture,
    last: SliceHeader,
    /// Nothing before it is there to refer to.
    is_start: bool,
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
    /// A frame that was left out (module doc): its slot is another one's.
    is_missing: bool,
}

/// What the picture order and the frame numbers of the next picture start from.
#[derive(Clone, Copy, Debug, Default)]
struct Order {
    /// A picture was decoded since the open or the last flush.
    started: bool,
    /// The start when that was no IDR picture, until one comes (module doc).
    led: Option<Led>,
    /// `PrevRefFrameNum`.
    reference_frame_num: u32,
    /// `prevFrameNum` and `prevFrameNumOffset`.
    frame_num: u32,
    frame_num_offset: i32,
    /// `prevPicOrderCntMsb` and `prevPicOrderCntLsb`.
    msb: i32,
    lsb: i32,
}

/// A start that is no IDR picture (module doc).
#[derive(Clone, Copy, Debug)]
struct Led {
    /// Its picture order.
    order: i32,
    /// No picture that is shown behind it was read yet.
    is_last: bool,
}

/// The order of one picture.
#[derive(Clone, Copy, Debug)]
struct Counts {
    orders: [i32; 2],
    msb: i32,
    frame_num_offset: i32,
}

impl H264Stream {
    pub(super) fn new(header: &[u8], is_reordered: bool) -> Result<Self, StreamError> {
        let mut stream = Self {
            sps: BTreeMap::new(),
            pps: BTreeMap::new(),
            references: Vec::new(),
            waiting: Waiting::of(is_reordered),
            order: Order::default(),
            slots: 0,
            status: 0,
        };
        for nal in annex_b_units(header) {
            stream.set(nal)?;
        }
        let first = stream.sps.values().next();
        let first = first.ok_or(MediaError::Malformed("H.264 without its parameter sets"))?;
        stream.slots = slots(first, is_reordered);
        Ok(stream)
    }

    pub(super) fn slots(&self) -> u8 {
        self.slots
    }

    pub(super) fn coded_size(&self) -> (u32, u32) {
        let size = |sps: &Sps| (u32::from(sps.width_mbs) * 16, u32::from(sps.height_mbs) * 16);
        self.sps.values().next().map_or((0, 0), size)
    }

    pub(super) fn origin(&self) -> (u32, u32) {
        self.sps.values().next().map_or((0, 0), |sps| sps.origin)
    }

    pub(super) fn flush(&mut self) {
        self.references.clear();
        self.waiting = Waiting::of(self.waiting.is_reordered);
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
                    let size = (sps.width_mbs, sps.height_mbs, info.width, info.height);
                    let colour = (still::matrix(info.color), info.full_range);
                    (size, sps.origin, info.chroma, info.bit_depth, colour)
                };
                let is_other =
                    self.sps.values().next().is_some_and(|old| shape(old) != shape(&sps));
                if is_other
                    || (self.slots > 0 && slots(&sps, self.waiting.is_reordered) > self.slots)
                {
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
            let slice = Slice { bytes: range_in(data, nal), tile: (0, 0) };
            let (sps, pps) = self.sets(h264::slice_pps_id(nal)?)?;
            let header = h264::slice(nal, sps, pps)?;
            match &mut open {
                Some(open) if is_same_picture(&open.last, &header) => {
                    if !header.is_intra {
                        if open.is_start {
                            return Err(no_keyframe().into());
                        }
                        if let Parameters::H264(p) = &mut open.picture.parameters {
                            // IntraPicFlag: only while every slice is.
                            p.bit_fields &= !(1 << 15);
                        }
                    }
                    open.picture.slices.push(slice);
                    open.last = header;
                }
                None if header.first_mb == 0 => {
                    let is_start = header.is_idr || !self.order.started;
                    if is_start && !header.is_intra {
                        return Err(no_keyframe().into());
                    }
                    let picture = self.begin(frame, &header, slice)?;
                    open = Some(Open { picture, last: header, is_start });
                }
                _ => return Err(MediaError::Malformed("H.264 slice of another picture").into()),
            }
        }
        let open = open.ok_or(MediaError::Malformed("H.264 sample without a picture"))?;
        Ok(Step::Decode(Box::new(open.picture)))
    }

    fn sets(&self, id: u8) -> Result<(&Sps, &Pps), MediaError> {
        let pps = self.pps.get(&id);
        let both = pps.and_then(|pps| Some((self.sps.get(&pps.sps_id)?, pps)));
        both.ok_or(MediaError::Malformed("H.264 slice without its parameter sets"))
    }

    /// The picture that starts with `header`, `frame` in the file, and what it leaves for the next one.
    fn begin(
        &mut self,
        frame: usize,
        header: &SliceHeader,
        slice: Slice,
    ) -> Result<Picture, StreamError> {
        let (sps, _) = self.sets(header.pps_id)?;
        let max_frame_num = 1 << sps.log2_max_frame_num;
        let limit = (usize::from(sps.max_num_ref_frames.max(1)), max_frame_num);
        let is_start = header.is_idr || !self.order.started;
        let led = self.order.led.filter(|_| !header.is_idr);
        let mut references = if is_start { Vec::new() } else { self.references.clone() };
        let last = self.order.reference_frame_num;
        if !is_start && header.frame_num != last && header.frame_num != (last + 1) % max_frame_num {
            if !sps.gaps_in_frame_num && !led.is_some_and(|led| led.is_last) {
                return Err(MediaError::Malformed("H.264 frame number after a lost frame").into());
            }
            fill(&mut references, (last, header.frame_num), limit)?;
        }
        if is_start {
            self.waiting.restart();
        }
        let (sps, pps) = self.sets(header.pps_id)?;
        let kept = references.iter().map(|reference| reference.slot);
        let slot = free_slot(self.slots, kept.chain(self.waiting.slots()))?;
        let counts = self.counts(header, sps);
        let shown_at = counts.orders[0].min(counts.orders[1]);
        if led.is_some_and(|led| shown_at < led.order) {
            let why = "H.264 picture that needs those before the keyframe it leads";
            return Err(MediaError::Malformed(why).into());
        }
        let led = if is_start && !header.is_idr {
            Some(Led { order: shown_at, is_last: true })
        } else {
            led.map(|led| Led { is_last: led.is_last && shown_at <= led.order, ..led })
        };
        let status = self.status.wrapping_add(1).max(1);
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
            led,
            frame_num: header.frame_num,
            frame_num_offset: counts.frame_num_offset,
            ..self.order
        };
        let mut own = Reference {
            frame_num: header.frame_num,
            orders: counts.orders,
            slot,
            long: None,
            is_missing: false,
        };
        if header.is_reference {
            let is_cleared = mark(&mut references, &mut own, &header.references, limit)?;
            order.reference_frame_num = own.frame_num;
            (order.msb, order.lsb) =
                (counts.msb, i32::try_from(header.pic_order_cnt_lsb).unwrap_or(0));
            if is_cleared {
                // memory_management_control_operation 5 (8.2.1): as after an IDR picture.
                (order.msb, order.lsb) = (0, own.orders[0]);
                (order.frame_num, order.frame_num_offset) = (0, 0);
                order.led = None;
                self.waiting.restart();
            }
            references.push(own);
        }
        self.waiting.put(frame, own.orders[0].min(own.orders[1]), slot);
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
                let lsb = i32::try_from(header.pic_order_cnt_lsb).unwrap_or(0);
                let (high, low) = match (header.is_idr, last.started) {
                    (true, _) => (0, 0),
                    // The count of a stream that starts here begins with its first picture.
                    (false, false) => (0, lsb),
                    (false, true) => (last.msb, last.lsb),
                };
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

/// The pictures `sps` asks for: what a decoder keeps and the one that is decoded. Where none waits for
/// another, those are its references: a set that does not say how many wait counts with the most its
/// level allows, up to 16.
fn slots(sps: &Sps, is_reordered: bool) -> u8 {
    let kept = if is_reordered { sps.buffering().frames } else { sps.max_num_ref_frames };
    kept.max(1) + 1
}

fn no_keyframe() -> MediaError {
    MediaError::Malformed("H.264 stream that starts without a keyframe")
}

/// Whether two slices belong to one picture (7.4.1.2.4).
fn is_same_picture(first: &SliceHeader, next: &SliceHeader) -> bool {
    let key = |header: &SliceHeader| {
        let SliceHeader { pps_id, frame_num, is_idr, idr_pic_id, is_reference, .. } = *header;
        let orders = (header.pic_order_cnt_lsb, header.delta_pic_order_cnt_bottom);
        let own = (pps_id, frame_num, is_idr, idr_pic_id, is_reference);
        (own, orders, header.delta_pic_order_cnt)
    };
    key(first) == key(next) && next.first_mb > first.first_mb
}

/// Whether the parameters of a picture can say all that `sps` asks for (`super`, module doc).
fn check(sps: &Sps) -> Result<(), Refusal> {
    represented(sps.info.chroma, (sps.info.bit_depth, sps.bit_depth_chroma))?;
    if !sps.frame_mbs_only || sps.transform_bypass || sps.separate_colour_plane {
        return Err(Refusal::Kind);
    }
    Ok(())
}

/// Puts the frames that were left out between the numbers `last` and `next` among the references (module
/// doc), as many as stay there.
fn fill(
    references: &mut Vec<Reference>,
    (last, next): (u32, u32),
    (limit, max_frame_num): (usize, u32),
) -> Result<(), MediaError> {
    let missing = (next + max_frame_num - last - 1) % max_frame_num;
    let slot = references.last().map_or(0, |reference| reference.slot);
    for back in (1..=missing.min(u32::try_from(limit).unwrap_or(16))).rev() {
        let frame_num = (next + max_frame_num - back) % max_frame_num;
        let mut own = Reference { frame_num, orders: [0; 2], slot, long: None, is_missing: true };
        mark(references, &mut own, &References::Sliding, (limit, max_frame_num))?;
        references.push(own);
    }
    Ok(())
}

/// The decoded reference picture marking (8.2.5) with the picture `own` and what its header `says`;
/// `true` when it cleared every reference and counter (operation 5).
fn mark(
    references: &mut Vec<Reference>,
    own: &mut Reference,
    says: &References,
    (limit, max_frame_num): (usize, u32),
) -> Result<bool, MediaError> {
    // PicNum: a frame number above the current one is from the cycle before.
    let current = i64::from(own.frame_num);
    let number = |reference: &Reference| {
        let number = i64::from(reference.frame_num);
        if number > current { number - i64::from(max_frame_num) } else { number }
    };
    let mut is_cleared = false;
    match says {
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
    let (mut numbers, mut missing) = ([0; 16], 0);
    let short_first = references.iter().filter(|r| r.long.is_none());
    let ordered = short_first.chain(references.iter().filter(|r| r.long.is_some()));
    let places = frames.iter_mut().zip(&mut counts).zip(&mut numbers);
    for (at, (((frame, count), frame_num), reference)) in places.zip(ordered).enumerate() {
        missing |= u16::from(reference.is_missing) << at;
        *frame = reference.slot | u8::from(reference.long.is_some()) << 7;
        *count = reference.orders;
        *frame_num = short(reference.long.unwrap_or(reference.frame_num));
    }
    // Both fields of every frame in the list.
    let named = u32::try_from(references.len().min(16)).unwrap_or(0);
    p.used_for_reference_flags = u32::MAX.checked_shr(32 - 2 * named).unwrap_or(0);
    p.non_existing_frame_flags = missing;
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

#[cfg(test)]
mod tests {
    use bsp_media::codec::nal::h264::PictureOrder;
    use bsp_media::test_support::nal_fixture;
    use bsp_model::clip::VideoCodec;

    use super::*;

    /// A set that does not say how many pictures wait leaves room for as many as its level allows: nine at
    /// this size. A file that stores its frames as they are shown needs none of it.
    #[test]
    fn a_decoder_keeps_room_for_pictures_that_wait_only_where_the_file_says_some_do() {
        let header = nal_fixture(VideoCodec::H264).header;
        let set = annex_b_units(&header).find(|nal| nal[0] & 0x1f == SPS).unwrap();
        let order = PictureOrder::Lsb { log2_max: 8 };
        let sps =
            Sps { order, restriction: None, max_num_ref_frames: 1, ..h264::sps(set).unwrap() };
        assert_eq!([true, false].map(|is_reordered| slots(&sps, is_reordered)), [10, 2]);
    }
}
