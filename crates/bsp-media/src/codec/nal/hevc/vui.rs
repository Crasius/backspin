//! The video usability information of an HEVC sequence parameter set (ITU-T H.265, E.2): the
//! colours, and the way past the timing and the buffer model to the extensions behind them.

use crate::codec::av1::ColorDescription;
use crate::codec::bits::Bits;
use crate::codec::nal::sps::vui_colours;
use crate::error::Result;

/// `vui_parameters()`: the colour description and the range; `sub_layers` is
/// `sps_max_sub_layers_minus1`.
pub(super) fn read(b: &mut Bits<'_>, sub_layers: u8) -> Result<(Option<ColorDescription>, bool)> {
    let colours = vui_colours(b)?;
    if b.flag()? {
        codes(b, 2)?; // where the chroma samples lie
    }
    b.bits(3)?; // neutral_chroma_indication_flag, field_seq_flag, frame_field_info_present_flag
    if b.flag()? {
        codes(b, 4)?; // the default display window
    }
    if b.flag()? {
        b.skip(64)?; // vui_num_units_in_tick, vui_time_scale
        if b.flag()? {
            b.ue()?; // vui_num_ticks_poc_diff_one_minus1
        }
        if b.flag()? {
            hrd(b, sub_layers)?;
        }
    }
    if b.flag()? {
        b.bits(3)?; // tiles_fixed_structure_flag, motion vectors over bounds, restricted lists
        codes(b, 5)?; // the segmentation, the sizes and the motion vectors' lengths
    }
    Ok(colours)
}

fn codes(b: &mut Bits<'_>, count: usize) -> Result<()> {
    (0..count).try_for_each(|_| b.ue().map(drop))
}

/// `hrd_parameters(1, sub_layers)` (E.2.2), read over.
fn hrd(b: &mut Bits<'_>, sub_layers: u8) -> Result<()> {
    let models = u32::from(b.flag()?) + u32::from(b.flag()?);
    let mut sub_pictures = false;
    if models > 0 {
        sub_pictures = b.flag()?;
        if sub_pictures {
            b.bits(19)?;
        }
        b.bits(8)?; // bit_rate_scale, cpb_size_scale
        if sub_pictures {
            b.bits(4)?; // cpb_size_du_scale
        }
        b.bits(15)?; // the lengths of the delays
    }
    for _ in 0..=sub_layers {
        let fixed = b.flag()? || b.flag()?;
        let low_delay = if fixed {
            b.ue()?; // elemental_duration_in_tc_minus1
            false
        } else {
            b.flag()?
        };
        let buffers = if low_delay { 1 } else { b.count()? + 1 };
        for _ in 0..models * buffers {
            codes(b, if sub_pictures { 4 } else { 2 })?;
            b.flag()?; // cbr_flag
        }
    }
    Ok(())
}
