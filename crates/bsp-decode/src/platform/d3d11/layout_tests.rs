//! The structures of `dxva` against the C compiler's view of `dxva.h`: every size and offset in
//! `tests/d3d11/dxva_layout.txt` (made by `tests/d3d11/layout_probe.c`, whose head says how).

use std::mem::{offset_of, size_of};

use super::dxva::{
    Av1Parameters, Av1Reference, Av1Tile, H264Matrices, H264Parameters, HevcMatrices,
    HevcParameters, HevcRangeParameters, ShortSlice,
};

const FIXTURE: &str = include_str!("../../../tests/d3d11/dxva_layout.txt");

macro_rules! layout {
    ($facts:expr, $c:literal => $t:ty { $($cf:literal: $($rf:ident).+),* $(,)? }) => {
        $facts.push(format!("size {} {}", $c, size_of::<$t>()));
        $($facts.push(format!("offset {} {} {}", $c, $cf, offset_of!($t, $($rf).+)));)*
    };
}

fn av1(facts: &mut Vec<String>) {
    layout!(facts, "DXVA_PicEntry_AV1" => Av1Reference {
        "wmmat": wmmat, "GlobalMotionFlags": global_motion_flags, "Index": index,
    });
    layout!(facts, "DXVA_PicParams_AV1" => Av1Parameters {
        "CurrPicTextureIndex": curr_pic_texture_index,
        "tiles.cols": tile_cols,
        "tiles.context_update_id": context_update_id,
        "tiles.widths": tile_widths,
        "tiles.heights": tile_heights,
        "coding.CodingParamToolFlags": coding_tool_flags,
        "format.FormatAndPictureInfoFlags": format_flags,
        "primary_ref_frame": primary_ref_frame,
        "frame_refs": frame_refs,
        "RefFrameMapTextureIndex": ref_frame_map_texture_index,
        "loop_filter.filter_level": filter_level,
        "loop_filter.sharpness_level": sharpness_level,
        "loop_filter.ControlFlags": loop_filter_flags,
        "loop_filter.ref_deltas": ref_deltas,
        "loop_filter.mode_deltas": mode_deltas,
        "loop_filter.delta_lf_res": delta_lf_res,
        "loop_filter.frame_restoration_type": frame_restoration_type,
        "loop_filter.log2_restoration_unit_size": log2_restoration_unit_size,
        "quantization.ControlFlags": quantization_flags,
        "quantization.base_qindex": base_qindex,
        "quantization.qm_y": qm_y,
        "cdef.ControlFlags": cdef_flags,
        "cdef.y_strengths": y_strengths,
        "cdef.uv_strengths": uv_strengths,
        "interp_filter": interp_filter,
        "segmentation.ControlFlags": segmentation_flags,
        "segmentation.feature_mask": feature_mask,
        "segmentation.feature_data": feature_data,
        "film_grain.ControlFlags": film_grain,
        "film_grain.grain_seed": film_grain.seed,
        "film_grain.scaling_points_y": film_grain.points_y,
        "film_grain.num_y_points": film_grain.num_y_points,
        "film_grain.scaling_points_cb": film_grain.points_cb,
        "film_grain.num_cb_points": film_grain.num_cb_points,
        "film_grain.scaling_points_cr": film_grain.points_cr,
        "film_grain.num_cr_points": film_grain.num_cr_points,
        "film_grain.ar_coeffs_y": film_grain.ar_coeffs_y,
        "film_grain.ar_coeffs_cb": film_grain.ar_coeffs_cb,
        "film_grain.ar_coeffs_cr": film_grain.ar_coeffs_cr,
        "film_grain.cb_mult": film_grain.cb_mult,
        "film_grain.cb_luma_mult": film_grain.cb_luma_mult,
        "film_grain.cr_mult": film_grain.cr_mult,
        "film_grain.cr_luma_mult": film_grain.cr_luma_mult,
        "film_grain.cb_offset": film_grain.cb_offset,
        "film_grain.cr_offset": film_grain.cr_offset,
        "StatusReportFeedbackNumber": status_report_feedback_number,
    });
    layout!(facts, "DXVA_Tile_AV1" => Av1Tile {
        "DataSize": data_size, "row": row, "column": column, "anchor_frame": anchor_frame,
    });
}

fn hevc(facts: &mut Vec<String>) {
    layout!(facts, "DXVA_PicParams_HEVC" => HevcParameters {
        "wFormatAndSequenceInfoFlags": format_flags,
        "CurrPic": curr_pic,
        "init_qp_minus26": init_qp_minus26,
        "wNumBitsForShortTermRPSInSlice": num_bits_for_short_term_set,
        "dwCodingParamToolFlags": coding_tool_flags,
        "dwCodingSettingPicturePropertyFlags": picture_flags,
        "pps_cb_qp_offset": cb_qp_offset,
        "column_width_minus1": column_width_minus1,
        "row_height_minus1": row_height_minus1,
        "diff_cu_qp_delta_depth": diff_cu_qp_delta_depth,
        "CurrPicOrderCntVal": curr_pic_order_cnt,
        "RefPicList": ref_pics,
        "PicOrderCntValList": pic_order_cnts,
        "RefPicSetStCurrBefore": st_curr_before,
        "RefPicSetStCurrAfter": st_curr_after,
        "RefPicSetLtCurr": lt_curr,
        "StatusReportFeedbackNumber": status_report_feedback_number,
    });
    layout!(facts, "DXVA_PicParams_HEVC_RangeExt" => HevcRangeParameters {
        "dwRangeExtensionFlags": range_flags,
        "diff_cu_chroma_qp_offset_depth": diff_cu_chroma_qp_offset_depth,
        "log2_sao_offset_scale_luma": log2_sao_offset_scale_luma,
        "log2_max_transform_skip_block_size_minus2": log2_max_transform_skip_size_minus2,
        "cb_qp_offset_list": cb_qp_offset_list,
        "chroma_qp_offset_list_len_minus1": chroma_qp_offset_list_len_minus1,
    });
    layout!(facts, "DXVA_Qmatrix_HEVC" => HevcMatrices {
        "ucScalingLists3": thirty_two,
        "ucScalingListDCCoefSizeID2": sixteen_dc,
        "ucScalingListDCCoefSizeID3": thirty_two_dc,
    });
}

fn h264(facts: &mut Vec<String>) {
    layout!(facts, "DXVA_PicParams_H264" => H264Parameters {
        "CurrPic": curr_pic,
        "wBitFields": bit_fields,
        "Reserved16Bits": reserved_16,
        "StatusReportFeedbackNumber": status_report_feedback_number,
        "RefFrameList": ref_frames,
        "CurrFieldOrderCnt": curr_field_order_cnt,
        "FieldOrderCntList": field_order_cnts,
        "pic_init_qs_minus26": pic_init_qs_minus26,
        "ContinuationFlag": continuation_flag,
        "FrameNumList": frame_nums,
        "UsedForReferenceFlags": used_for_reference_flags,
        "frame_num": frame_num,
        "direct_8x8_inference_flag": direct_8x8_inference_flag,
        "slice_group_map_type": slice_group_map_type,
        "SliceGroupMap": slice_group_map,
    });
    layout!(facts, "DXVA_Qmatrix_H264" => H264Matrices { "bScalingLists8x8": eight });
    layout!(facts, "DXVA_Slice_H264_Short" => ShortSlice {
        "SliceBytesInBuffer": bytes, "wBadSliceChopping": bad_chopping,
    });
    layout!(facts, "DXVA_Slice_HEVC_Short" => ShortSlice {});
}

#[test]
fn every_structure_lies_as_the_c_compiler_lays_it_out() {
    let mut facts = Vec::new();
    av1(&mut facts);
    hevc(&mut facts);
    h264(&mut facts);
    let wanted: Vec<&str> = FIXTURE.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    assert_eq!(facts, wanted);
}
