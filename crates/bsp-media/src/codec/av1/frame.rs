//! The frame header of AV1 (AV1 spec 5.9, `uncompressed_header()`): everything a graphics card's
//! decoder is told about a frame besides the tiles themselves. Hardware decodes the tiles only; the
//! header, and what one frame takes over from the frames before it, is the caller's to read.
//!
//! - **[`FrameHeaders`]** holds what the headers of a stream refer to: the sequence header in force
//!   and, for each of the eight reference slots, what the frame in it left behind (7.20 and 7.21).
//!   [`FrameHeaders::read`] reads one header, [`FrameHeaders::finish`] puts its frame into the slots
//!   it refreshes.
//! - **A lost frame shows.** A slot whose update got lost still holds the frame before it, which looks
//!   like any other. The headers say what they expect there: the frames' numbers (5.9.4), the order
//!   hints of all references in a frame that is resilient against errors, and whether a frame may be
//!   shown again. A slot that holds another frame is empty from then on ([`FrameHeaders::is_empty`]), and
//!   a header that refers to an empty slot is an error.
//! - Written from the spec. The names are the spec's, in snake case, so a field can be looked up.
//!
//! A damaged header ends in an error, never in a panic (RS-DONT-04): slots, tiles and points are
//! read through checked access, and every loop is bound by the spec's own limits.

#![warn(clippy::string_slice, clippy::indexing_slicing)]

mod tools;

use super::sequence::{SELECT, Sequence};
use crate::codec::bits::Bits;
use crate::error::{MediaError, Result};

/// `NUM_REF_FRAMES`: the reference slots.
pub const SLOTS: usize = 8;
/// `REFS_PER_FRAME`: the references of one inter frame, `LAST_FRAME` to `ALTREF_FRAME`.
pub const REFS: usize = 7;
/// `MAX_TILE_COLS` and `MAX_TILE_ROWS`.
pub const MAX_TILES: usize = 64;
/// `PRIMARY_REF_NONE`.
pub const NO_PRIMARY: u8 = 7;
const SEGMENTS: usize = 8;
const FEATURES: usize = 8;
const ALL_SLOTS: u8 = 0xff;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameType {
    #[default]
    Key = 0,
    Inter = 1,
    IntraOnly = 2,
    Switch = 3,
}

impl FrameType {
    fn of(value: u32) -> Self {
        match value {
            0 => Self::Key,
            1 => Self::Inter,
            2 => Self::IntraOnly,
            _ => Self::Switch,
        }
    }

    pub fn is_intra(self) -> bool {
        matches!(self, Self::Key | Self::IntraOnly)
    }
}

/// The size of a frame (5.9.5 to 5.9.8): the picture as it is shown, and the narrower one that is
/// coded when super-resolution widens it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameSize {
    pub upscaled_width: u32,
    pub width: u32,
    pub height: u32,
    /// `SuperresDenom`: 8 without super-resolution.
    pub superres_denom: u8,
}

/// `tile_info()` (5.9.15): the tiles' sizes in superblocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tiles {
    pub cols: u8,
    pub rows: u8,
    pub widths: [u16; MAX_TILES],
    pub heights: [u16; MAX_TILES],
    /// `TileColsLog2 + TileRowsLog2`.
    pub bits: u32,
    /// `TileSizeBytes`.
    pub size_bytes: u32,
    pub context_update_id: u16,
}

impl Default for Tiles {
    fn default() -> Self {
        let (widths, heights) = ([0; MAX_TILES], [0; MAX_TILES]);
        Self { cols: 0, rows: 0, widths, heights, bits: 0, size_bytes: 0, context_update_id: 0 }
    }
}

/// `quantization_params()` and `delta_q_params()` (5.9.12, 5.9.17).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Quantization {
    pub base_q_idx: u8,
    pub y_dc: i8,
    pub u_dc: i8,
    pub u_ac: i8,
    pub v_dc: i8,
    pub v_ac: i8,
    /// `qm_y`, `qm_u` and `qm_v`, when the frame uses quantiser matrices.
    pub matrices: Option<[u8; 3]>,
    pub delta_q_present: bool,
    pub delta_q_res: u8,
}

/// `segmentation_params()` (5.9.14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "the flags of the spec's syntax")]
pub struct Segmentation {
    pub enabled: bool,
    pub update_map: bool,
    pub temporal_update: bool,
    pub update_data: bool,
    /// Per segment the features that are on, feature `n` in bit `n`.
    pub features: [u8; SEGMENTS],
    pub data: [[i16; FEATURES]; SEGMENTS],
}

/// `loop_filter_params()` and `delta_lf_params()` (5.9.11, 5.9.18).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "the flags of the spec's syntax")]
pub struct LoopFilter {
    /// Luma across and down, then the two chroma planes.
    pub levels: [u8; 4],
    pub sharpness: u8,
    pub delta_enabled: bool,
    pub delta_update: bool,
    pub ref_deltas: [i8; SLOTS],
    pub mode_deltas: [i8; 2],
    pub delta_lf_present: bool,
    pub delta_lf_res: u8,
    pub delta_lf_multi: bool,
}

/// `cdef_params()` (5.9.19), the strengths as they are coded: the secondary one from 0 to 3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cdef {
    pub damping_minus_3: u8,
    pub bits: u8,
    /// Primary and secondary strength.
    pub y: [(u8, u8); 8],
    pub uv: [(u8, u8); 8],
}

/// `lr_params()` (5.9.20).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Restoration {
    /// `FrameRestorationType` per plane: none, Wiener, self-guided, switchable.
    pub kinds: [u8; 3],
    /// `Log2(LoopRestorationSize)` per plane; `None` when no plane is restored.
    pub sizes: Option<[u8; 3]>,
}

/// The global motion towards one reference (5.9.24).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Motion {
    /// `GmType`: identity, translation, rotation with zoom, affine.
    pub kind: u8,
    pub params: [i32; 6],
}

impl Default for Motion {
    fn default() -> Self {
        Self { kind: 0, params: [0, 0, 1 << 16, 0, 0, 1 << 16] }
    }
}

impl Motion {
    /// Whether a block can be warped by it: `warpValid` of the shear process (7.11.3.6).
    pub fn is_warp_valid(&self) -> bool {
        tools::is_warp_valid(&self.params)
    }
}

/// `film_grain_params()` (5.9.30): the noise that is added to a picture as it is shown. The coefficients
/// and offsets stand as they are coded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FilmGrain {
    pub seed: u16,
    /// The scaling functions: a value and its scale at each point.
    pub points_y: [[u8; 2]; 14],
    pub num_y_points: u8,
    pub points_cb: [[u8; 2]; 10],
    pub num_cb_points: u8,
    pub points_cr: [[u8; 2]; 10],
    pub num_cr_points: u8,
    pub chroma_from_luma: bool,
    pub scaling_minus_8: u8,
    pub ar_coeff_lag: u8,
    pub ar_coeffs_y: [u8; 24],
    pub ar_coeffs_cb: [u8; 25],
    pub ar_coeffs_cr: [u8; 25],
    pub ar_coeff_shift_minus_6: u8,
    pub scale_shift: u8,
    pub cb: GrainBlend,
    pub cr: GrainBlend,
    pub has_overlap: bool,
    /// `clip_to_restricted_range`.
    pub is_clipped: bool,
}

/// How a chroma plane's grain follows its own value and the luma's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GrainBlend {
    pub mult: u8,
    pub luma_mult: u8,
    pub offset: u16,
}

/// One frame header (module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "the flags of the spec's syntax")]
pub struct FrameHeader {
    pub frame_type: FrameType,
    pub show_frame: bool,
    pub showable_frame: bool,
    pub error_resilient_mode: bool,
    pub disable_cdf_update: bool,
    pub allow_screen_content_tools: bool,
    pub force_integer_mv: bool,
    pub frame_id: u32,
    pub order_hint: u8,
    pub primary_ref_frame: u8,
    pub refresh_frame_flags: u8,
    pub size: FrameSize,
    /// `RenderWidth` and `RenderHeight`: the size the picture is meant to be shown at.
    pub render_size: (u32, u32),
    pub allow_intrabc: bool,
    /// The slot of each reference.
    pub ref_frame_idx: [u8; REFS],
    pub allow_high_precision_mv: bool,
    /// `interpolation_filter`: 4 for a filter per block.
    pub interpolation_filter: u8,
    pub is_motion_mode_switchable: bool,
    pub use_ref_frame_mvs: bool,
    pub disable_frame_end_update_cdf: bool,
    pub tiles: Tiles,
    pub quantization: Quantization,
    pub segmentation: Segmentation,
    pub loop_filter: LoopFilter,
    pub cdef: Cdef,
    pub restoration: Restoration,
    /// `TxMode`: 4x4 only, the largest, chosen per block.
    pub tx_mode: u8,
    pub reference_select: bool,
    pub skip_mode_present: bool,
    pub allow_warped_motion: bool,
    pub reduced_tx_set: bool,
    /// Towards each of the seven references.
    pub motion: [Motion; REFS],
    /// The noise that is added to the picture that is shown, if any is.
    pub film_grain: Option<FilmGrain>,
}

/// What [`FrameHeaders::read`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Header {
    /// `show_existing_frame`: the frame in this slot is shown again; nothing is decoded.
    ShowExisting(u8),
    /// A frame to decode.
    Frame(Box<FrameHeader>),
}

/// What the frame in a reference slot left for the headers after it (7.20).
#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    header: FrameHeader,
}

/// The slots whose frame is not the one the stream means (module doc, A lost frame shows): slot `n` in
/// bit `n`.
type Stale = u8;

/// The frame headers of one stream (module doc).
#[derive(Clone, Debug)]
pub struct FrameHeaders {
    sequence: Sequence,
    slots: [Option<Slot>; SLOTS],
}

/// One header while it is read: the reader, the sequence and the slots it refers to.
struct Reading<'a, 'b> {
    b: Bits<'a>,
    sequence: &'b Sequence,
    slots: &'b [Option<Slot>; SLOTS],
    stale: Stale,
    /// `temporal_id` and `spatial_id` of the OBU.
    layer: (u32, u32),
}

impl FrameHeaders {
    pub fn new(sequence: Sequence) -> Self {
        Self { sequence, slots: [None; SLOTS] }
    }

    pub fn sequence(&self) -> &Sequence {
        &self.sequence
    }

    /// A sequence header that comes with a keyframe; the slots stay until that keyframe.
    pub fn set_sequence(&mut self, sequence: Sequence) {
        self.sequence = sequence;
    }

    /// Reads the header at the start of `payload`, of an `OBU_FRAME` or an `OBU_FRAME_HEADER` whose
    /// header names `layer` (temporal, spatial); the bits it took come with it. It empties the slots
    /// that hold another frame than the header says.
    pub fn read(&mut self, payload: &[u8], layer: (u32, u32)) -> Result<(Header, usize)> {
        let (sequence, slots) = (&self.sequence, &self.slots);
        let mut reading = Reading { b: Bits::new(payload), sequence, slots, stale: 0, layer };
        let header = reading.uncompressed_header()?;
        let (bits, stale) = (reading.b.position(), reading.stale);
        for (at, slot) in self.slots.iter_mut().enumerate() {
            slot.take_if(|_| stale >> at & 1 == 1);
        }
        Ok((header, bits))
    }

    /// Whether `slot` holds no frame that can be referred to.
    pub fn is_empty(&self, slot: usize) -> bool {
        self.slots.get(slot).is_none_or(Option::is_none)
    }

    /// The reference frame update process (7.20) for a frame that was decoded.
    pub fn finish(&mut self, header: &FrameHeader) {
        self.refresh(header.refresh_frame_flags, header);
    }

    /// The same for a keyframe that is shown again: it takes every slot (7.21) and is not shown a third
    /// time (6.8.2). `false` when the slot holds another kind of frame, which changes nothing.
    pub fn show_existing(&mut self, slot: u8) -> bool {
        let shown = self.slots.get(usize::from(slot)).copied().flatten();
        let key = shown.filter(|slot| slot.header.frame_type == FrameType::Key);
        if let Some(Slot { header }) = &key {
            self.refresh(ALL_SLOTS, &FrameHeader { showable_frame: false, ..*header });
        }
        key.is_some()
    }

    fn refresh(&mut self, flags: u8, header: &FrameHeader) {
        for (at, slot) in self.slots.iter_mut().enumerate() {
            if flags >> at & 1 == 1 {
                *slot = Some(Slot { header: *header });
            }
        }
    }

    /// Forgets the reference frames: the next frame is a keyframe.
    pub fn reset(&mut self) {
        self.slots = [None; SLOTS];
    }
}

fn missing() -> MediaError {
    MediaError::Malformed("AV1 frame without its reference")
}

impl Reading<'_, '_> {
    /// The frame in `slot`, or the error of a header that refers to an empty one.
    fn slot(&self, slot: u8) -> Result<&FrameHeader> {
        let at = usize::from(slot);
        let held =
            self.slots.get(at).and_then(Option::as_ref).filter(|_| self.stale >> at & 1 == 0);
        held.map(|slot| &slot.header).ok_or_else(missing)
    }

    /// Marks the slots stale whose frame `is_other`.
    fn empty(&mut self, is_other: impl Fn(usize, &FrameHeader) -> bool) {
        for (at, slot) in self.slots.iter().enumerate() {
            if slot.as_ref().is_some_and(|slot| is_other(at, &slot.header)) {
                self.stale |= 1 << at;
            }
        }
    }

    /// `mark_ref_frames()` (5.9.4): a frame number too far back is one of a round before.
    fn mark_ref_frames(&mut self, own: u32) {
        let s = self.sequence;
        let (cycle, near) = (1 << s.frame_id_bits, 1 << s.delta_frame_id_bits);
        self.empty(|_, held| {
            let back = (own + cycle - held.frame_id) % cycle;
            back > near
        });
    }

    /// `RefOrderHint` of `slot`; an empty one counts as 0 (5.9.2, at a keyframe).
    fn order_hint_of(&self, slot: u8) -> u8 {
        self.slot(slot).map_or(0, |header| header.order_hint)
    }

    fn uncompressed_header(&mut self) -> Result<Header> {
        let s = self.sequence;
        let mut h = FrameHeader { show_frame: true, ..FrameHeader::default() };
        if s.info.reduced_still_picture_header {
            h.error_resilient_mode = true;
        } else {
            if self.b.flag()? {
                let slot = self.b.small(3)?;
                self.presentation_time(s.has_decoder_model)?;
                let id = if s.has_frame_ids { Some(self.b.bits(s.frame_id_bits)?) } else { None };
                let shown = self.slot(slot)?;
                if !shown.showable_frame || id.is_some_and(|id| id != shown.frame_id) {
                    return Err(MediaError::Malformed("AV1 frame that is shown again"));
                }
                return Ok(Header::ShowExisting(slot));
            }
            h.frame_type = FrameType::of(self.b.bits(2)?);
            h.show_frame = self.b.flag()?;
            self.presentation_time(h.show_frame && s.has_decoder_model)?;
            h.showable_frame =
                if h.show_frame { h.frame_type != FrameType::Key } else { self.b.flag()? };
            let resets = h.frame_type == FrameType::Key && h.show_frame;
            h.error_resilient_mode =
                resets || h.frame_type == FrameType::Switch || self.b.flag()?;
        }
        self.tools_and_ids(&mut h)?;
        self.references(&mut h)?;
        self.coding(&mut h)?;
        Ok(Header::Frame(Box::new(h)))
    }

    /// `temporal_point_info()` where `present` and the pictures are not evenly spaced.
    fn presentation_time(&mut self, present: bool) -> Result<()> {
        if present && !self.sequence.equal_picture_interval {
            self.b.bits(self.sequence.presentation_time_bits)?;
        }
        Ok(())
    }

    /// From `disable_cdf_update` to `buffer_removal_time`.
    fn tools_and_ids(&mut self, h: &mut FrameHeader) -> Result<()> {
        let s = self.sequence;
        let intra = h.frame_type.is_intra();
        h.disable_cdf_update = self.b.flag()?;
        h.allow_screen_content_tools = match s.force_screen_content_tools {
            SELECT => self.b.flag()?,
            forced => forced == 1,
        };
        if h.allow_screen_content_tools {
            h.force_integer_mv = match s.force_integer_mv {
                SELECT => self.b.flag()?,
                forced => forced == 1,
            };
        }
        h.force_integer_mv |= intra;
        if s.has_frame_ids {
            h.frame_id = self.b.bits(s.frame_id_bits)?;
            self.mark_ref_frames(h.frame_id);
        }
        let size_override = match h.frame_type {
            FrameType::Switch => true,
            _ if s.info.reduced_still_picture_header => false,
            _ => self.b.flag()?,
        };
        h.order_hint = self.b.small(s.order_hint_bits)?;
        let alone = intra || h.error_resilient_mode;
        h.primary_ref_frame = if alone { NO_PRIMARY } else { self.b.small(3)? };
        if s.has_decoder_model && self.b.flag()? {
            for point in &s.operating_points {
                if point.has_decoder_model && point.holds(self.layer) {
                    self.b.bits(s.buffer_removal_time_bits)?;
                }
            }
        }
        h.refresh_frame_flags = match h.frame_type {
            FrameType::Switch => ALL_SLOTS,
            FrameType::Key if h.show_frame => ALL_SLOTS,
            _ => self.b.byte()?,
        };
        if h.error_resilient_mode
            && s.order_hint_bits > 0
            && (!intra || h.refresh_frame_flags != ALL_SLOTS)
        {
            let mut hints = [0; SLOTS];
            for hint in &mut hints {
                *hint = self.b.small(s.order_hint_bits)?;
            }
            self.empty(|at, held| hints.get(at).is_none_or(|hint| *hint != held.order_hint));
        }
        if intra {
            self.frame_size(h, size_override)?;
            self.render_size(h)?;
            if h.allow_screen_content_tools && h.size.upscaled_width == h.size.width {
                h.allow_intrabc = self.b.flag()?;
            }
        } else {
            self.reference_slots(h)?;
            if size_override && !h.error_resilient_mode {
                self.frame_size_with_refs(h)?;
            } else {
                self.frame_size(h, size_override)?;
                self.render_size(h)?;
            }
        }
        Ok(())
    }

    /// `ref_frame_idx`, spelled out or derived from two of them (7.8).
    fn reference_slots(&mut self, h: &mut FrameHeader) -> Result<()> {
        let s = self.sequence;
        let short = s.order_hint_bits > 0 && self.b.flag()?;
        if short {
            let (last, gold) = (self.b.small(3)?, self.b.small(3)?);
            let hints =
                std::array::from_fn(|slot| self.order_hint_of(u8::try_from(slot).unwrap_or(0)));
            h.ref_frame_idx = tools::frame_refs(last, gold, hints, h.order_hint, s.order_hint_bits);
        }
        for slot in &mut h.ref_frame_idx {
            if !short {
                *slot = self.b.small(3)?;
            }
            let held = self.slots.get(usize::from(*slot)).and_then(Option::as_ref);
            if s.has_frame_ids {
                let back = self.b.bits(s.delta_frame_id_bits)? + 1;
                let cycle = 1 << s.frame_id_bits;
                let expected = (h.frame_id + cycle - back) % cycle;
                if held.is_some_and(|held| held.header.frame_id != expected) {
                    return Err(missing());
                }
            }
        }
        for slot in h.ref_frame_idx {
            self.slot(slot)?;
        }
        Ok(())
    }

    fn frame_size(&mut self, h: &mut FrameHeader, size_override: bool) -> Result<()> {
        let s = self.sequence;
        let (width, height) = if size_override {
            (self.b.bits(s.width_bits)? + 1, self.b.bits(s.height_bits)? + 1)
        } else {
            (s.info.max_width, s.info.max_height)
        };
        self.superres(h, width, height)
    }

    /// `superres_params()`: the coded width of a frame shown `upscaled_width` wide.
    fn superres(&mut self, h: &mut FrameHeader, upscaled_width: u32, height: u32) -> Result<()> {
        let widened = self.sequence.has_superres && self.b.flag()?;
        let superres_denom = if widened { self.b.small(3)? + 9 } else { 8 };
        let denom = u32::from(superres_denom);
        let width = (upscaled_width * 8 + denom / 2) / denom;
        h.size = FrameSize { upscaled_width, width, height, superres_denom };
        Ok(())
    }

    fn render_size(&mut self, h: &mut FrameHeader) -> Result<()> {
        h.render_size = if self.b.flag()? {
            (self.b.bits(16)? + 1, self.b.bits(16)? + 1)
        } else {
            (h.size.upscaled_width, h.size.height)
        };
        Ok(())
    }

    fn frame_size_with_refs(&mut self, h: &mut FrameHeader) -> Result<()> {
        for slot in h.ref_frame_idx {
            if self.b.flag()? {
                let FrameHeader { size, render_size, .. } = *self.slot(slot)?;
                h.render_size = render_size;
                return self.superres(h, size.upscaled_width, size.height);
            }
        }
        self.frame_size(h, true)?;
        self.render_size(h)
    }

    /// The rest of the inter frame's branch, up to `disable_frame_end_update_cdf`.
    fn references(&mut self, h: &mut FrameHeader) -> Result<()> {
        let s = self.sequence;
        if !h.frame_type.is_intra() {
            h.allow_high_precision_mv = !h.force_integer_mv && self.b.flag()?;
            h.interpolation_filter = if self.b.flag()? { 4 } else { self.b.small(2)? };
            h.is_motion_mode_switchable = self.b.flag()?;
            h.use_ref_frame_mvs =
                !h.error_resilient_mode && s.has_ref_frame_mvs && self.b.flag()?;
        }
        h.disable_frame_end_update_cdf =
            s.info.reduced_still_picture_header || h.disable_cdf_update || self.b.flag()?;
        // setup_past_independence() or load_previous().
        h.loop_filter.ref_deltas = tools::REF_DELTAS;
        if h.primary_ref_frame != NO_PRIMARY {
            let previous = *self.primary(h)?;
            h.loop_filter.ref_deltas = previous.loop_filter.ref_deltas;
            h.loop_filter.mode_deltas = previous.loop_filter.mode_deltas;
            h.segmentation.features = previous.segmentation.features;
            h.segmentation.data = previous.segmentation.data;
        }
        Ok(())
    }

    /// The frame `primary_ref_frame` names.
    fn primary(&self, h: &FrameHeader) -> Result<&FrameHeader> {
        let slot = h.ref_frame_idx.get(usize::from(h.primary_ref_frame)).copied();
        self.slot(slot.ok_or_else(missing)?)
    }

    /// From `tile_info()` to the end.
    fn coding(&mut self, h: &mut FrameHeader) -> Result<()> {
        let s = self.sequence;
        let intra = h.frame_type.is_intra();
        h.tiles = tools::tile_info(&mut self.b, h.size, s.use_128x128_superblock)?;
        tools::quantization(&mut self.b, s, &mut h.quantization)?;
        tools::segmentation(&mut self.b, h.primary_ref_frame, &mut h.segmentation)?;
        if h.quantization.base_q_idx > 0 && self.b.flag()? {
            h.quantization.delta_q_present = true;
            h.quantization.delta_q_res = self.b.small(2)?;
            if !h.allow_intrabc && self.b.flag()? {
                h.loop_filter.delta_lf_present = true;
                h.loop_filter.delta_lf_res = self.b.small(2)?;
                h.loop_filter.delta_lf_multi = self.b.flag()?;
            }
        }
        let lossless = tools::is_lossless(&h.quantization, &h.segmentation);
        tools::loop_filter(&mut self.b, s, lossless || h.allow_intrabc, &mut h.loop_filter)?;
        if s.has_cdef && !lossless && !h.allow_intrabc {
            h.cdef = tools::cdef(&mut self.b, s)?;
        }
        let all_lossless = lossless && h.size.width == h.size.upscaled_width;
        if s.has_restoration && !all_lossless && !h.allow_intrabc {
            h.restoration = tools::restoration(&mut self.b, s)?;
        }
        h.tx_mode = if lossless { 0 } else { 1 + u8::from(self.b.flag()?) };
        h.reference_select = !intra && self.b.flag()?;
        h.skip_mode_present =
            h.reference_select && self.is_skip_mode_allowed(h) && self.b.flag()?;
        h.allow_warped_motion =
            !intra && !h.error_resilient_mode && s.has_warped_motion && self.b.flag()?;
        h.reduced_tx_set = self.b.flag()?;
        if !intra {
            let previous = match h.primary_ref_frame {
                NO_PRIMARY => [Motion::default(); REFS],
                _ => self.primary(h)?.motion,
            };
            for (motion, previous) in h.motion.iter_mut().zip(&previous) {
                *motion = tools::motion(&mut self.b, previous, h.allow_high_precision_mv)?;
            }
        }
        if s.has_film_grain && (h.show_frame || h.showable_frame) && self.b.flag()? {
            let (slots, stale) = (self.slots, self.stale);
            let of_reference = |slot: u8| {
                let is_held = h.ref_frame_idx.contains(&slot) && stale >> slot & 1 == 0;
                let held = slots.get(usize::from(slot)).and_then(Option::as_ref);
                let held = held.filter(|_| is_held).ok_or_else(missing)?;
                Ok(held.header.film_grain)
            };
            h.film_grain = tools::film_grain(&mut self.b, s, h.frame_type, of_reference)?;
        }
        Ok(())
    }

    /// `skipModeAllowed` (5.9.22): a reference before the frame, and one after it or a second one
    /// before.
    fn is_skip_mode_allowed(&self, h: &FrameHeader) -> bool {
        let bits = self.sequence.order_hint_bits;
        if bits == 0 {
            return false;
        }
        let distance = |a, b| tools::relative_distance(a, b, bits);
        let hints = h.ref_frame_idx.map(|slot| self.order_hint_of(slot));
        let before = hints.iter().filter(|hint| distance(**hint, h.order_hint) < 0);
        let Some(nearest) = before.copied().reduce(|a, b| if distance(b, a) > 0 { b } else { a })
        else {
            return false;
        };
        hints.iter().any(|hint| distance(*hint, h.order_hint) > 0 || distance(*hint, nearest) < 0)
    }
}
