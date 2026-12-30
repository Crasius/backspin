//! The AV1 side of `super`: frames, tiles and the eight reference slots of the stream.

use bsp_media::codec::av1::frame::{FilmGrain, FrameHeader, FrameHeaders, Header, SLOTS, Tiles};
use bsp_media::codec::av1::{
    Chroma, OBU_FRAME, OBU_FRAME_HEADER, OBU_SEQUENCE_HEADER, OBU_TILE_GROUP, Obu, Sequence,
    SequenceInfo, obus,
};
use bsp_media::codec::bits::Bits;
use bsp_media::{MediaError, still};

use super::{
    Parameters, Picture, Slice, Step, StreamError, byte, flags, free_slot, range_in, represented,
    short,
};
use crate::error::Refusal;
use crate::platform::d3d11::dxva::{Av1Grain, Av1Parameters, Av1Reference, Plain};

/// No picture (`RefFrameMapTextureIndex`, `Index`).
const NONE: u8 = 0xff;

pub(crate) struct Av1Stream {
    headers: FrameHeaders,
    /// The picture in each reference slot of the stream, with its size.
    references: [Option<(u8, (u32, u32))>; SLOTS],
    /// The frame whose tiles are being collected.
    open: Option<Open>,
}

/// A frame between its header and its last tile.
struct Open {
    header: FrameHeader,
    slot: u8,
    slices: Vec<Slice>,
}

/// The first sequence header of `header`.
fn sequence(header: &[u8]) -> Result<Sequence, MediaError> {
    for obu in obus(header) {
        let obu = obu?;
        if obu.kind == OBU_SEQUENCE_HEADER {
            return Sequence::read(obu.payload);
        }
    }
    Err(MediaError::Malformed("AV1 without its sequence header"))
}

impl Av1Stream {
    pub(super) fn new(header: &[u8]) -> Result<Self, StreamError> {
        let headers = FrameHeaders::new(sequence(header)?);
        let info = &headers.sequence().info;
        represented(info.chroma, (info.bit_depth, info.bit_depth))?;
        Ok(Self { headers, references: [None; SLOTS], open: None })
    }

    /// One for each reference slot and the frame that is decoded.
    pub(super) const fn slots() -> u8 {
        9
    }

    pub(super) fn coded_size(&self) -> (u32, u32) {
        let info = &self.headers.sequence().info;
        (info.max_width, info.max_height)
    }

    pub(super) fn flush(&mut self) {
        self.headers.reset();
        self.references = [None; SLOTS];
        self.open = None;
    }

    pub(super) fn read(&mut self, sample: &[u8]) -> Result<Vec<Step>, StreamError> {
        self.open = None;
        let mut steps = Vec::new();
        for obu in obus(sample) {
            let obu = obu?;
            if !self.is_decoded(&obu) {
                continue;
            }
            match obu.kind {
                OBU_SEQUENCE_HEADER => self.change_sequence(obu.payload)?,
                OBU_FRAME_HEADER | OBU_FRAME if self.open.is_some() => {
                    return Err(MediaError::Malformed("AV1 frame inside another").into());
                }
                OBU_FRAME_HEADER => steps.extend(self.header(&obu)?.0.map(Step::Show)),
                OBU_FRAME => {
                    let (_, rest) = self.header(&obu)?;
                    self.tiles(sample, rest)?;
                }
                OBU_TILE_GROUP => self.tiles(sample, obu.payload)?,
                _ => {}
            }
            if let Some(open) = self.take_whole() {
                // Shown before the next one is decoded: nothing may refer to it, and then its slot is
                // the next one's.
                let shown = open.header.show_frame.then_some(Step::Show(open.slot));
                steps.push(Step::Decode(Box::new(self.close(open))));
                steps.extend(shown);
            }
        }
        if self.open.is_some() {
            return Err(MediaError::Truncated("AV1 frame without all its tiles").into());
        }
        if steps.iter().filter(|step| matches!(step, Step::Show(_))).count() != 1 {
            return Err(MediaError::Malformed("AV1 sample without its one picture").into());
        }
        Ok(steps)
    }

    /// Whether the OBU belongs to the operating point that is played, the first one
    /// (`drop_obu()`).
    fn is_decoded(&self, obu: &Obu<'_>) -> bool {
        let point = self.headers.sequence().operating_points.first();
        obu.kind == OBU_SEQUENCE_HEADER
            || obu.header.len() < 2
            || point.is_none_or(|point| point.holds(obu.layer()))
    }

    /// A sequence header inside the stream, of the same pictures in the same colours.
    fn change_sequence(&mut self, payload: &[u8]) -> Result<(), StreamError> {
        let sequence = Sequence::read(payload)?;
        let (new, old) = (&sequence.info, &self.headers.sequence().info);
        let shape = |info: &SequenceInfo| {
            let colour = (still::matrix(info.color), info.full_range);
            (info.max_width, info.max_height, info.bit_depth, info.chroma, colour)
        };
        if shape(new) != shape(old) {
            return Err(Refusal::Changes.into());
        }
        self.headers.set_sequence(sequence);
        Ok(())
    }

    /// Reads the frame header of `obu`: opens its frame, or answers the picture an existing one
    /// shows again. What follows the header comes with it.
    fn header<'a>(&mut self, obu: &Obu<'a>) -> Result<(Option<u8>, &'a [u8]), StreamError> {
        let (header, bits) = self.headers.read(obu.payload, obu.layer())?;
        for (at, reference) in self.references.iter_mut().enumerate() {
            // The header may have found the frame in it to be another one (`FrameHeaders`).
            reference.take_if(|_| self.headers.is_empty(at));
        }
        let rest = obu.payload.get(bits.div_ceil(8)..).unwrap_or_default();
        match header {
            Header::ShowExisting(at) => {
                let missing = MediaError::Malformed("AV1 frame shown again");
                let existing = self.references.get(usize::from(at)).copied().flatten();
                let existing = existing.ok_or(missing)?;
                if self.headers.show_existing(at) {
                    self.references = [Some(existing); SLOTS];
                }
                Ok((Some(existing.0), rest))
            }
            Header::Frame(header) => {
                self.check(&header)?;
                let used = self.references.iter().flatten().map(|(slot, _)| *slot);
                let slot = free_slot(Self::slots(), used)?;
                self.open = Some(Open { header: *header, slot, slices: Vec::new() });
                Ok((None, rest))
            }
        }
    }

    /// Whether the picture of `header` is what the card writes: as large as the sequence says and shown at
    /// that size.
    fn check(&self, header: &FrameHeader) -> Result<(), Refusal> {
        let own = (header.size.upscaled_width, header.size.height);
        if own != self.coded_size() {
            return Err(Refusal::Changes);
        }
        if header.render_size != own {
            return Err(Refusal::Crop);
        }
        if header.size.superres_denom != 8 {
            // Coded narrower than it is shown: NVIDIA's driver (32.0.16.2101 on an RTX 5090) shows the
            // picture before it once more and says nothing, for FFmpeg's decoder as for this one.
            return Err(Refusal::Kind);
        }
        Ok(())
    }

    /// Reads a tile group (AV1 spec 5.11.1) of the open frame.
    fn tiles(&mut self, sample: &[u8], group: &[u8]) -> Result<(), MediaError> {
        let open = self.open.as_mut().ok_or(MediaError::Malformed("AV1 tiles without a frame"))?;
        let Tiles { cols, rows, bits, size_bytes, .. } = open.header.tiles;
        let count = u32::from(cols) * u32::from(rows);
        let mut b = Bits::new(group);
        let (mut first, mut last) = (0, count.saturating_sub(1));
        if count > 1 && b.flag()? {
            (first, last) = (b.bits(bits)?, b.bits(bits)?);
        }
        let next = u32::try_from(open.slices.len()).unwrap_or(u32::MAX);
        if first != next || last < first || last >= count {
            return Err(MediaError::Malformed("AV1 tile group"));
        }
        let mut rest = b.rest();
        for tile in first..=last {
            let bytes = if tile == last {
                std::mem::take(&mut rest)
            } else {
                let mut b = Bits::new(rest);
                let size = usize::try_from(b.le(size_bytes)?).unwrap_or(usize::MAX);
                let cut = b.rest().split_at_checked(size.saturating_add(1));
                let (bytes, tail) = cut.ok_or(MediaError::Truncated("AV1 tile"))?;
                rest = tail;
                bytes
            };
            if bytes.is_empty() {
                return Err(MediaError::Truncated("AV1 tile"));
            }
            let place = (short(tile / u32::from(cols)), short(tile % u32::from(cols)));
            open.slices.push(Slice { bytes: range_in(sample, bytes), tile: place });
        }
        Ok(())
    }

    /// The open frame, once all its tiles are there.
    fn take_whole(&mut self) -> Option<Open> {
        self.open.take_if(|open| {
            let Tiles { cols, rows, .. } = open.header.tiles;
            open.slices.len() == usize::from(cols) * usize::from(rows)
        })
    }

    /// The picture of a whole frame; the frame then takes the reference slots it refreshes.
    fn close(&mut self, open: Open) -> Picture {
        let Open { header, slot, slices } = open;
        let parameters = Parameters::Av1(self.parameters(&header, slot));
        self.headers.finish(&header);
        let size = (header.size.upscaled_width, header.size.height);
        for (at, reference) in self.references.iter_mut().enumerate() {
            if header.refresh_frame_flags >> at & 1 == 1 {
                *reference = Some((slot, size));
            }
        }
        Picture { parameters, matrices: None, slices, slot }
    }

    /// The driver's parameters. `StatusReportFeedbackNumber` stays 0: nobody asks for a report, and
    /// NVIDIA's driver ends the process at the first picture that carries one (measured with
    /// 32.0.16.2101 on an RTX 5090; `FFmpeg` leaves it out for the same reason).
    fn parameters(&self, h: &FrameHeader, slot: u8) -> Av1Parameters {
        let s = self.headers.sequence();
        let mut p = Av1Parameters::zeroed();
        (p.width, p.height) = (h.size.upscaled_width, h.size.height);
        (p.max_width, p.max_height) = (s.info.max_width, s.info.max_height);
        p.curr_pic_texture_index = slot;
        p.superres_denom = h.size.superres_denom;
        (p.bitdepth, p.seq_profile) = (s.info.bit_depth, s.info.profile);
        (p.tile_cols, p.tile_rows) = (h.tiles.cols, h.tiles.rows);
        p.context_update_id = h.tiles.context_update_id;
        (p.tile_widths, p.tile_heights) = (h.tiles.widths, h.tiles.heights);
        p.coding_tool_flags = coding_tools(s, h);
        p.format_flags = format(s, h);
        p.primary_ref_frame = h.primary_ref_frame;
        (p.order_hint, p.order_hint_bits) = (h.order_hint, byte(s.order_hint_bits));
        p.frame_refs = std::array::from_fn(|at| self.reference(h, at));
        p.ref_frame_map_texture_index =
            self.references.map(|reference| reference.map_or(NONE, |(slot, _)| slot));
        loop_filter(&mut p, h);
        quantization(&mut p, h);
        p.cdef_flags = h.cdef.damping_minus_3 | h.cdef.bits << 2;
        let strength = |(primary, secondary): (u8, u8)| primary | secondary << 6;
        (p.y_strengths, p.uv_strengths) = (h.cdef.y.map(strength), h.cdef.uv.map(strength));
        p.interp_filter = h.interpolation_filter;
        let seg = &h.segmentation;
        p.segmentation_flags =
            byte(flags(&[seg.enabled, seg.update_map, seg.update_data, seg.temporal_update]));
        (p.feature_mask, p.feature_data) = (seg.features, seg.data);
        if let Some(grain) = &h.film_grain {
            p.film_grain = film_grain(s, grain);
        }
        p
    }

    /// `frame_refs[at]`: the slot of the stream it names, its size and the motion towards it.
    fn reference(&self, h: &FrameHeader, at: usize) -> Av1Reference {
        let mut entry = Av1Reference::zeroed();
        entry.index = NONE;
        let motion = h.motion.get(at).copied().unwrap_or_default();
        entry.wmmat = motion.params;
        entry.global_motion_flags = u8::from(!motion.is_warp_valid()) | motion.kind << 1;
        if h.frame_type.is_intra() {
            return entry;
        }
        let named = h.ref_frame_idx.get(at).copied().unwrap_or(NONE);
        if let Some((_, size)) = self.references.get(usize::from(named)).copied().flatten() {
            entry.index = named;
            (entry.width, entry.height) = size;
        }
        entry
    }
}

/// `CodingParamToolFlags`.
fn coding_tools(s: &Sequence, h: &FrameHeader) -> u32 {
    let low = flags(&[
        s.use_128x128_superblock,
        s.has_intra_edge_filter,
        s.has_interintra_compound,
        s.has_masked_compound,
        h.allow_warped_motion,
        s.has_dual_filter,
        s.has_jnt_comp,
        h.allow_screen_content_tools,
        h.force_integer_mv,
        s.has_cdef,
        s.has_restoration,
        s.has_film_grain,
        h.allow_intrabc,
        h.allow_high_precision_mv,
        h.is_motion_mode_switchable,
        s.has_filter_intra,
        h.disable_frame_end_update_cdf,
        h.disable_cdf_update,
        h.reference_select,
        h.skip_mode_present,
        h.reduced_tx_set,
        // Super-resolution: a frame that asks for it is refused (`Av1Stream::check`).
        false,
    ]);
    // reference_frame_update: a frame that is decoded always ends with it.
    let high = flags(&[h.use_ref_frame_mvs, s.has_ref_frame_mvs, true]);
    low | u32::from(h.tx_mode) << 22 | high << 24
}

/// `FormatAndPictureInfoFlags`.
fn format(s: &Sequence, h: &FrameHeader) -> u8 {
    let chroma = s.info.chroma;
    let rest = flags(&[
        h.show_frame,
        h.showable_frame,
        chroma != Chroma::Yuv444,
        matches!(chroma, Chroma::Yuv420 | Chroma::Mono),
        chroma == Chroma::Mono,
    ]);
    h.frame_type as u8 | byte(rest) << 2
}

/// The grain, which the card adds to the picture it writes and leaves out of the references it keeps.
fn film_grain(s: &Sequence, g: &FilmGrain) -> Av1Grain {
    let is_identity = s.info.color.is_some_and(|colour| colour.matrix == 0);
    let low = u32::from(g.scaling_minus_8) << 1
        | u32::from(g.chroma_from_luma) << 3
        | u32::from(g.ar_coeff_lag) << 4
        | u32::from(g.ar_coeff_shift_minus_6) << 6
        | u32::from(g.scale_shift) << 8;
    let mut p = Av1Grain::zeroed();
    p.flags = short(1 | low | flags(&[g.has_overlap, g.is_clipped, is_identity]) << 10);
    p.seed = g.seed;
    (p.points_y, p.num_y_points) = (g.points_y, g.num_y_points);
    (p.points_cb, p.num_cb_points) = (g.points_cb, g.num_cb_points);
    (p.points_cr, p.num_cr_points) = (g.points_cr, g.num_cr_points);
    (p.ar_coeffs_y, p.ar_coeffs_cb) = (g.ar_coeffs_y, g.ar_coeffs_cb);
    p.ar_coeffs_cr = g.ar_coeffs_cr;
    (p.cb_mult, p.cb_luma_mult, p.cb_offset) = (g.cb.mult, g.cb.luma_mult, g.cb.offset);
    (p.cr_mult, p.cr_luma_mult, p.cr_offset) = (g.cr.mult, g.cr.luma_mult, g.cr.offset);
    p
}

fn loop_filter(p: &mut Av1Parameters, h: &FrameHeader) {
    let filter = &h.loop_filter;
    let [across, down, u, v] = filter.levels;
    p.filter_level = [across, down];
    (p.filter_level_u, p.filter_level_v) = (u, v);
    p.sharpness_level = filter.sharpness;
    p.loop_filter_flags = byte(flags(&[
        filter.delta_enabled,
        filter.delta_update,
        filter.delta_lf_multi,
        filter.delta_lf_present,
    ]));
    (p.ref_deltas, p.mode_deltas) = (filter.ref_deltas, filter.mode_deltas);
    p.delta_lf_res = filter.delta_lf_res;
    p.frame_restoration_type = h.restoration.kinds;
    // Without restoration FFmpeg and Chromium hand the drivers 3 and 0; the field is unread then.
    p.log2_restoration_unit_size = h.restoration.sizes.unwrap_or([3; 3]).map(u16::from);
}

fn quantization(p: &mut Av1Parameters, h: &FrameHeader) {
    let q = &h.quantization;
    p.quantization_flags = u8::from(q.delta_q_present) | q.delta_q_res << 1;
    p.base_qindex = q.base_q_idx;
    (p.y_dc_delta_q, p.u_dc_delta_q, p.v_dc_delta_q) = (q.y_dc, q.u_dc, q.v_dc);
    (p.u_ac_delta_q, p.v_ac_delta_q) = (q.u_ac, q.v_ac);
    [p.qm_y, p.qm_u, p.qm_v] = q.matrices.unwrap_or([NONE; 3]);
}
