//! The parts of the AV1 frame header that read their own syntax and no reference slot: tiles,
//! quantiser, segments, filters, global motion and film grain (AV1 spec 5.9.11 to 5.9.30), and the
//! two derivations a header asks for: the references of the short signalling (7.8) and whether a
//! global motion can warp (7.11.3.6).

use super::{
    Cdef, FEATURES, FilmGrain, FrameSize, FrameType, GrainBlend, LoopFilter, MAX_TILES, Motion,
    NO_PRIMARY, Quantization, REFS, Restoration, SEGMENTS, SLOTS, Segmentation, Tiles,
};
use crate::codec::av1::Chroma;
use crate::codec::av1::sequence::Sequence;
use crate::codec::bits::Bits;
use crate::error::{MediaError, Result};

/// `loop_filter_ref_deltas` after `setup_past_independence()`.
pub(super) const REF_DELTAS: [i8; SLOTS] = [1, 0, 0, 0, -1, 0, -1, -1];

/// `WARPEDMODEL_PREC_BITS`.
const WARP_BITS: u32 = 16;

/// `get_relative_dist()` (7.4) in a stream whose order hints have `bits` bits.
pub(super) fn relative_distance(a: u8, b: u8, bits: u32) -> i32 {
    let half = 1 << bits.saturating_sub(1);
    let difference = i32::from(a) - i32::from(b);
    (difference & (half - 1)) - (difference & half)
}

/// The set frame refs process (7.8): the seven references from two of them and the slots' order
/// hints.
pub(super) fn frame_refs(
    last: u8,
    gold: u8,
    hints: [u8; SLOTS],
    order_hint: u8,
    bits: u32,
) -> [u8; REFS] {
    // Slots with their distance from the frame: negative before it.
    let distances = hints.map(|hint| relative_distance(hint, order_hint, bits));
    let slots = || (0_u8..).zip(distances);
    let mut refs = [None; REFS];
    let mut used = [false; SLOTS];
    let mut give = |at: usize, slot: Option<u8>, used: &mut [bool; SLOTS]| {
        if let Some(taken) = slot.and_then(|slot| used.get_mut(usize::from(slot))) {
            *taken = true;
        }
        if let Some(reference) = refs.get_mut(at).filter(|reference| reference.is_none()) {
            *reference = slot;
        }
    };
    let is_free = |used: &[bool; SLOTS], slot: u8| used.get(usize::from(slot)) == Some(&false);
    // Among equal distances the spec's loops keep the last one for "latest", the first one for
    // "earliest".
    let latest = |used: &[bool; SLOTS], after: bool| {
        let fits = slots().filter(|(slot, d)| is_free(used, *slot) && (*d >= 0) == after);
        fits.max_by_key(|(slot, d)| (*d, *slot)).map(|(slot, _)| slot)
    };
    let earliest_after = |used: &[bool; SLOTS]| {
        let fits = slots().filter(|(slot, d)| is_free(used, *slot) && *d >= 0);
        fits.min_by_key(|(slot, d)| (*d, *slot)).map(|(slot, _)| slot)
    };
    give(0, Some(last), &mut used);
    give(3, Some(gold), &mut used);
    // ALTREF_FRAME is the latest one after the frame, BWDREF_FRAME and ALTREF2_FRAME the earliest.
    let slot = latest(&used, true);
    give(6, slot, &mut used);
    for at in [4, 5] {
        let slot = earliest_after(&used);
        give(at, slot, &mut used);
    }
    let missing: [bool; REFS] = refs.map(|reference| reference.is_none());
    let earliest = slots().min_by_key(|(slot, d)| (*d, *slot)).map_or(0, |(slot, _)| slot);
    for at in [1, 2, 4, 5, 6] {
        if missing.get(at) == Some(&true) {
            let slot = latest(&used, false);
            if let Some(taken) = slot.and_then(|slot| used.get_mut(usize::from(slot))) {
                *taken = true;
            }
            if let Some(reference) = refs.get_mut(at) {
                *reference = slot;
            }
        }
    }
    refs.map(|reference| reference.unwrap_or(earliest))
}

/// `tile_log2()`: the smallest `k` with `block << k` at least `target`.
fn tile_log2(block: u32, target: u32) -> u32 {
    (0..31).find(|k| block << k >= target).unwrap_or(31)
}

/// `tile_info()` (5.9.15) of a frame of `size`.
pub(super) fn tile_info(b: &mut Bits<'_>, size: FrameSize, large: bool) -> Result<Tiles> {
    // Superblocks are 128 or 64 samples wide; the frame's size counts in blocks of 8.
    let shift = if large { 7 } else { 6 };
    let superblocks = |samples: u32| (samples.div_ceil(8) * 8).div_ceil(1 << shift);
    let (cols, rows) = (superblocks(size.width), superblocks(size.height));
    let max_width = 4096 >> shift;
    let max_area = (4096 * 2304) >> (2 * shift);
    let limit = u32::try_from(MAX_TILES).unwrap_or(64);
    let min_cols_log2 = tile_log2(max_width, cols);
    let min_log2 = min_cols_log2.max(tile_log2(max_area, rows * cols));
    let mut tiles = Tiles::default();
    let cols_log2;
    let rows_log2;
    if b.flag()? {
        cols_log2 = increments(b, min_cols_log2, tile_log2(1, cols.min(limit)))?;
        tiles.cols = uniform(cols, cols_log2, &mut tiles.widths)?;
        let min_rows_log2 = min_log2.saturating_sub(cols_log2);
        rows_log2 = increments(b, min_rows_log2, tile_log2(1, rows.min(limit)))?;
        tiles.rows = uniform(rows, rows_log2, &mut tiles.heights)?;
    } else {
        let (count, widest) = spelled(b, cols, max_width, &mut tiles.widths)?;
        tiles.cols = count;
        cols_log2 = tile_log2(1, u32::from(count));
        let area = if min_log2 > 0 { (rows * cols) >> (min_log2 + 1) } else { rows * cols };
        let max_height = (area / widest.max(1)).max(1);
        (tiles.rows, _) = spelled(b, rows, max_height, &mut tiles.heights)?;
        rows_log2 = tile_log2(1, u32::from(tiles.rows));
    }
    tiles.bits = cols_log2 + rows_log2;
    if tiles.bits > 0 {
        tiles.context_update_id = u16::try_from(b.bits(tiles.bits)?).unwrap_or(0);
        tiles.size_bytes = b.bits(2)? + 1;
    }
    Ok(tiles)
}

/// A logarithm from `min` that grows by one per set bit, up to `max`.
fn increments(b: &mut Bits<'_>, min: u32, max: u32) -> Result<u32> {
    let mut value = min;
    while value < max && b.flag()? {
        value += 1;
    }
    Ok(value)
}

fn too_many_tiles() -> MediaError {
    MediaError::Malformed("AV1 tiles")
}

/// `total` superblocks in tiles of one size, the last one smaller; how many there are.
fn uniform(total: u32, log2: u32, sizes: &mut [u16; MAX_TILES]) -> Result<u8> {
    let each = (total + (1 << log2) - 1) >> log2;
    let count = total.div_ceil(each.max(1));
    for at in 0..count {
        let size = each.min(total - at * each);
        let slot = usize::try_from(at).ok().and_then(|at| sizes.get_mut(at));
        *slot.ok_or_else(too_many_tiles)? = u16::try_from(size).unwrap_or(0);
    }
    u8::try_from(count).map_err(|_| too_many_tiles())
}

/// `total` superblocks in tiles whose sizes are coded, none above `max`; how many, and the
/// largest.
fn spelled(
    b: &mut Bits<'_>,
    total: u32,
    max: u32,
    sizes: &mut [u16; MAX_TILES],
) -> Result<(u8, u32)> {
    let (mut start, mut count, mut widest) = (0, 0_u8, 0);
    while start < total {
        let size = b.ns((total - start).min(max))? + 1;
        let slot = sizes.get_mut(usize::from(count)).ok_or_else(too_many_tiles)?;
        *slot = u16::try_from(size).unwrap_or(0);
        widest = widest.max(size);
        start += size;
        count += 1;
    }
    Ok((count, widest))
}

/// `read_delta_q()` and the loop filter's deltas: a small signed number.
fn delta(b: &mut Bits<'_>) -> Result<i8> {
    Ok(i8::try_from(b.su(7)?).unwrap_or(0))
}

fn delta_q(b: &mut Bits<'_>) -> Result<i8> {
    if b.flag()? { delta(b) } else { Ok(0) }
}

fn has_colour(s: &Sequence) -> bool {
    s.info.chroma != Chroma::Mono
}

/// `quantization_params()` (5.9.12).
pub(super) fn quantization(b: &mut Bits<'_>, s: &Sequence, q: &mut Quantization) -> Result<()> {
    q.base_q_idx = b.byte()?;
    q.y_dc = delta_q(b)?;
    if has_colour(s) {
        let apart = s.separate_uv_delta_q && b.flag()?;
        (q.u_dc, q.u_ac) = (delta_q(b)?, delta_q(b)?);
        (q.v_dc, q.v_ac) = if apart { (delta_q(b)?, delta_q(b)?) } else { (q.u_dc, q.u_ac) };
    }
    if b.flag()? {
        let (luma, blue) = (b.small(4)?, b.small(4)?);
        let red = if s.separate_uv_delta_q { b.small(4)? } else { blue };
        q.matrices = Some([luma, blue, red]);
    }
    Ok(())
}

/// `Segmentation_Feature_Bits`, `_Signed` and `_Max`.
const FEATURE_KINDS: [(u32, bool, i16); FEATURES] = [
    (8, true, 255),
    (6, true, 63),
    (6, true, 63),
    (6, true, 63),
    (6, true, 63),
    (3, false, 7),
    (0, false, 0),
    (0, false, 0),
];

/// `segmentation_params()` (5.9.14), over the features loaded from the primary reference.
pub(super) fn segmentation(b: &mut Bits<'_>, primary: u8, seg: &mut Segmentation) -> Result<()> {
    seg.enabled = b.flag()?;
    if !seg.enabled {
        *seg = Segmentation::default();
        return Ok(());
    }
    if primary == NO_PRIMARY {
        (seg.update_map, seg.update_data) = (true, true);
    } else {
        seg.update_map = b.flag()?;
        seg.temporal_update = seg.update_map && b.flag()?;
        seg.update_data = b.flag()?;
    }
    if !seg.update_data {
        return Ok(());
    }
    for (features, data) in seg.features.iter_mut().zip(&mut seg.data) {
        *features = 0;
        for ((at, value), (bits, signed, max)) in data.iter_mut().enumerate().zip(FEATURE_KINDS) {
            *value = 0;
            if b.flag()? {
                *features |= 1 << at;
                *value = if signed {
                    b.su(bits + 1)?.clamp(-max, max)
                } else {
                    i16::from(b.small(bits)?).min(max)
                };
            }
        }
    }
    Ok(())
}

/// `CodedLossless`: every segment at quantiser 0 without an offset.
pub(super) fn is_lossless(q: &Quantization, seg: &Segmentation) -> bool {
    let offsets = [q.y_dc, q.u_dc, q.u_ac, q.v_dc, q.v_ac];
    let base = i32::from(q.base_q_idx);
    offsets == [0; 5]
        && (0..SEGMENTS).all(|segment| {
            let own = seg.enabled && seg.features.get(segment).is_some_and(|f| f & 1 == 1);
            let data = seg.data.get(segment).and_then(|data| data.first()).copied().unwrap_or(0);
            let index = if own { base + i32::from(data) } else { base };
            index <= 0
        })
}

/// `loop_filter_params()` (5.9.11), over the deltas loaded from the primary reference; `off` for a
/// lossless frame or one that copies within itself.
pub(super) fn loop_filter(
    b: &mut Bits<'_>,
    s: &Sequence,
    off: bool,
    filter: &mut LoopFilter,
) -> Result<()> {
    if off {
        (filter.ref_deltas, filter.mode_deltas) = (REF_DELTAS, [0; 2]);
        return Ok(());
    }
    let (across, down) = (b.small(6)?, b.small(6)?);
    let coloured = has_colour(s) && (across > 0 || down > 0);
    let (u, v) = if coloured { (b.small(6)?, b.small(6)?) } else { (0, 0) };
    filter.levels = [across, down, u, v];
    filter.sharpness = b.small(3)?;
    filter.delta_enabled = b.flag()?;
    filter.delta_update = filter.delta_enabled && b.flag()?;
    if filter.delta_update {
        for value in filter.ref_deltas.iter_mut().chain(&mut filter.mode_deltas) {
            if b.flag()? {
                *value = delta(b)?;
            }
        }
    }
    Ok(())
}

/// `cdef_params()` (5.9.19) of a frame that has them.
pub(super) fn cdef(b: &mut Bits<'_>, s: &Sequence) -> Result<Cdef> {
    let mut cdef = Cdef { damping_minus_3: b.small(2)?, bits: b.small(2)?, ..Cdef::default() };
    for (y, uv) in cdef.y.iter_mut().zip(&mut cdef.uv).take(1 << cdef.bits) {
        *y = (b.small(4)?, b.small(2)?);
        if has_colour(s) {
            *uv = (b.small(4)?, b.small(2)?);
        }
    }
    Ok(cdef)
}

/// `lr_params()` (5.9.20) of a frame that has them.
pub(super) fn restoration(b: &mut Bits<'_>, s: &Sequence) -> Result<Restoration> {
    let mut lr = Restoration::default();
    for kind in lr.kinds.iter_mut().take(if has_colour(s) { 3 } else { 1 }) {
        // Remap_Lr_Type.
        *kind = match b.bits(2)? {
            0 => 0,
            1 => 3,
            2 => 1,
            _ => 2,
        };
    }
    if lr.kinds == [0; 3] {
        return Ok(lr);
    }
    let is_larger = s.use_128x128_superblock || b.flag()?;
    let shift = if is_larger { 1 + b.small(1)? } else { 0 };
    let halved = s.info.chroma == Chroma::Yuv420 && lr.kinds[1..] != [0; 2];
    let colour = 6 + shift - if halved { b.small(1)? } else { 0 };
    lr.sizes = Some([6 + shift, colour, colour]);
    Ok(lr)
}

/// The motion towards one reference (`global_motion_params()`, 5.9.24), coded against `previous`,
/// that of the primary reference.
pub(super) fn motion(b: &mut Bits<'_>, previous: &Motion, precise: bool) -> Result<Motion> {
    let mut motion = Motion::default();
    if !b.flag()? {
        return Ok(motion);
    }
    let is_rot_zoom = b.flag()?;
    let is_translation = !is_rot_zoom && b.flag()?;
    motion.kind = match (is_rot_zoom, is_translation) {
        (true, _) => 2,
        (_, true) => 1,
        _ => 3,
    };
    let less = u32::from(!precise);
    // GM_ABS_*_BITS and GM_*_PREC_BITS.
    let shape = (12, 15);
    let place = if motion.kind == 1 { (9 - less, 3 - less) } else { (12, 6) };
    let was = previous.params;
    let [p0, p1, p2, p3, p4, p5] = &mut motion.params;
    let [w0, w1, w2, w3, w4, w5] = was;
    if motion.kind >= 2 {
        *p2 = global_param(b, w2, shape, true)?;
        *p3 = global_param(b, w3, shape, false)?;
        if motion.kind == 3 {
            *p4 = global_param(b, w4, shape, false)?;
            *p5 = global_param(b, w5, shape, true)?;
        } else {
            (*p4, *p5) = (-*p3, *p2);
        }
    }
    *p0 = global_param(b, w0, place, false)?;
    *p1 = global_param(b, w1, place, false)?;
    Ok(motion)
}

/// `read_global_param()` (5.9.25); `diagonal` for the two parameters whose neutral value is one.
fn global_param(
    b: &mut Bits<'_>,
    previous: i32,
    (abs_bits, precision): (u32, u32),
    diagonal: bool,
) -> Result<i32> {
    let shift = WARP_BITS - precision;
    let one = i32::from(diagonal);
    let max = 1 << abs_bits;
    let reference = (previous >> shift) - (one << precision);
    let value = signed_subexp(b, -max, max + 1, reference)?;
    Ok((value << shift) + (one << WARP_BITS))
}

/// `decode_signed_subexp_with_ref()` (5.9.26 to 5.9.28).
fn signed_subexp(b: &mut Bits<'_>, low: i32, high: i32, reference: i32) -> Result<i32> {
    let (symbols, r) = (high - low, reference - low);
    let v = subexp(b, symbols)?;
    let value = if r * 2 <= symbols {
        inverse_recenter(r, v)
    } else {
        symbols - 1 - inverse_recenter(symbols - 1 - r, v)
    };
    Ok(value + low)
}

/// `decode_subexp()` (5.9.28).
fn subexp(b: &mut Bits<'_>, symbols: i32) -> Result<i32> {
    let (mut start, mut width) = (0, 3);
    let signed = |value: u32| i32::try_from(value).unwrap_or(0);
    loop {
        let step = 1 << width;
        if symbols <= start + 3 * step {
            let left = u32::try_from(symbols - start).unwrap_or(1);
            return Ok(start + signed(b.ns(left)?));
        }
        if !b.flag()? {
            return Ok(start + signed(b.bits(width)?));
        }
        // The first two rounds have the same width.
        width += u32::from(start > 0);
        start += step;
    }
}

fn inverse_recenter(r: i32, v: i32) -> i32 {
    match v {
        _ if v > 2 * r => v,
        _ if v & 1 == 1 => r - ((v + 1) >> 1),
        _ => r + (v >> 1),
    }
}

/// `Round2Signed()`.
fn round_signed(value: i64, bits: u32) -> i64 {
    let half = 1_i64 << bits >> 1;
    if value < 0 { -((-value + half) >> bits) } else { (value + half) >> bits }
}

/// The shear process (7.11.3.6): whether the parameters warp a block.
pub(super) fn is_warp_valid(params: &[i32; 6]) -> bool {
    let [_, _, p2, p3, p4, p5] = params.map(i64::from);
    if p2 <= 0 {
        return false;
    }
    let clip = |value: i64| value.clamp(i64::from(i16::MIN), i64::from(i16::MAX));
    // The resolve divisor process (7.11.3.7); Div_Lut[f] is 2^22 / (256 + f), rounded.
    let floor = p2.ilog2();
    let rest = p2 - (1 << floor);
    let entry = if floor > 8 { round_signed(rest, floor - 8) } else { rest << (8 - floor) };
    let divisor = 256 + entry;
    let factor = ((1 << 22) + divisor / 2) / divisor;
    let shift = floor + 14;
    let one = 1 << WARP_BITS;
    let alpha = clip(p2 - one);
    let beta = clip(p3);
    let gamma = clip(round_signed((p4 << WARP_BITS) * factor, shift));
    let delta = clip(p5 - round_signed(p3 * p4 * factor, shift) - one);
    // WARP_PARAM_REDUCE_BITS.
    let [alpha, beta, gamma, delta] =
        [alpha, beta, gamma, delta].map(|value| (round_signed(value, 6) << 6).abs());
    4 * alpha + 7 * beta < one && 4 * gamma + 4 * delta < one
}

/// `film_grain_params()` (5.9.30) behind `apply_grain`. `of_reference` finds the grain of the frame in a
/// slot, which a frame may take over with a seed of its own.
pub(super) fn film_grain(
    b: &mut Bits<'_>,
    s: &Sequence,
    frame: FrameType,
    of_reference: impl Fn(u8) -> Result<Option<FilmGrain>>,
) -> Result<Option<FilmGrain>> {
    let seed = u16::try_from(b.bits(16)?).unwrap_or(0);
    // update_grain
    if frame == FrameType::Inter && !b.flag()? {
        let grain = of_reference(b.small(3)?)?;
        return Ok(grain.map(|grain| FilmGrain { seed, ..grain }));
    }
    let mut g = FilmGrain { seed, ..FilmGrain::default() };
    g.num_y_points = points(b, &mut g.points_y)?;
    g.chroma_from_luma = has_colour(s) && b.flag()?;
    let is_bare = !has_colour(s)
        || g.chroma_from_luma
        || (s.info.chroma == Chroma::Yuv420 && g.num_y_points == 0);
    if !is_bare {
        g.num_cb_points = points(b, &mut g.points_cb)?;
        g.num_cr_points = points(b, &mut g.points_cr)?;
    }
    g.scaling_minus_8 = b.small(2)?;
    g.ar_coeff_lag = b.small(2)?;
    let lag = usize::from(g.ar_coeff_lag);
    let (luma, has_luma) = (2 * lag * (lag + 1), g.num_y_points > 0);
    let coeffs = |b: &mut Bits<'_>, all: &mut [u8], count: usize| -> Result<()> {
        all.iter_mut().take(count).try_for_each(|coeff| b.byte().map(|read| *coeff = read))
    };
    if has_luma {
        coeffs(b, &mut g.ar_coeffs_y, luma)?;
    }
    let (from_luma, chroma) = (g.chroma_from_luma, luma + usize::from(has_luma));
    if from_luma || g.num_cb_points > 0 {
        coeffs(b, &mut g.ar_coeffs_cb, chroma)?;
    }
    if from_luma || g.num_cr_points > 0 {
        coeffs(b, &mut g.ar_coeffs_cr, chroma)?;
    }
    (g.ar_coeff_shift_minus_6, g.scale_shift) = (b.small(2)?, b.small(2)?);
    let blend = |b: &mut Bits<'_>| -> Result<GrainBlend> {
        let (mult, luma_mult) = (b.byte()?, b.byte()?);
        Ok(GrainBlend { mult, luma_mult, offset: u16::try_from(b.bits(9)?).unwrap_or(0) })
    };
    if g.num_cb_points > 0 {
        g.cb = blend(b)?;
    }
    if g.num_cr_points > 0 {
        g.cr = blend(b)?;
    }
    (g.has_overlap, g.is_clipped) = (b.flag()?, b.flag()?);
    Ok(Some(g))
}

/// The points of a scaling function, a value and its scale each; how many there are.
fn points<const N: usize>(b: &mut Bits<'_>, points: &mut [[u8; 2]; N]) -> Result<u8> {
    let count = b.small(4)?;
    if usize::from(count) > N {
        return Err(MediaError::Malformed("AV1 film grain"));
    }
    for point in points.iter_mut().take(usize::from(count)) {
        *point = [b.byte()?, b.byte()?];
    }
    Ok(count)
}
