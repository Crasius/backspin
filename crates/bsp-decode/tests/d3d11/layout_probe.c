/*
 * Prints the size and the field offsets of every structure of dxva.h that bsp-decode declares
 * itself (src/platform/d3d11/dxva.rs). The output is the fixture dxva_layout.txt next to this file,
 * which the layout test compares with size_of and offset_of! of the Rust side.
 *
 * Build and run from the repository root in a `cmd` shell (Windows SDK 10.0.26100.0):
 *
 *   call "C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat"
 *   cl /nologo /W4 /WX /wd4201 /TC /Fo:tmp\ /Fe:tmp\dxva_layout_probe.exe crates\bsp-decode\tests\d3d11\layout_probe.c
 *   tmp\dxva_layout_probe.exe > crates\bsp-decode\tests\d3d11\dxva_layout.txt
 */
#include <stddef.h>
#include <stdio.h>
#include <windows.h>
#include <d3d9.h>
#include <dxva.h>

#define SIZE(T) printf("size %s %u\n", #T, (unsigned)sizeof(T))
#define OFF(T, f) printf("offset %s %s %u\n", #T, #f, (unsigned)offsetof(T, f))

int main(void)
{
    SIZE(DXVA_PicEntry_AV1);
    OFF(DXVA_PicEntry_AV1, wmmat);
    OFF(DXVA_PicEntry_AV1, GlobalMotionFlags);
    OFF(DXVA_PicEntry_AV1, Index);

    SIZE(DXVA_PicParams_AV1);
    OFF(DXVA_PicParams_AV1, CurrPicTextureIndex);
    OFF(DXVA_PicParams_AV1, tiles.cols);
    OFF(DXVA_PicParams_AV1, tiles.context_update_id);
    OFF(DXVA_PicParams_AV1, tiles.widths);
    OFF(DXVA_PicParams_AV1, tiles.heights);
    OFF(DXVA_PicParams_AV1, coding.CodingParamToolFlags);
    OFF(DXVA_PicParams_AV1, format.FormatAndPictureInfoFlags);
    OFF(DXVA_PicParams_AV1, primary_ref_frame);
    OFF(DXVA_PicParams_AV1, frame_refs);
    OFF(DXVA_PicParams_AV1, RefFrameMapTextureIndex);
    OFF(DXVA_PicParams_AV1, loop_filter.filter_level);
    OFF(DXVA_PicParams_AV1, loop_filter.sharpness_level);
    OFF(DXVA_PicParams_AV1, loop_filter.ControlFlags);
    OFF(DXVA_PicParams_AV1, loop_filter.ref_deltas);
    OFF(DXVA_PicParams_AV1, loop_filter.mode_deltas);
    OFF(DXVA_PicParams_AV1, loop_filter.delta_lf_res);
    OFF(DXVA_PicParams_AV1, loop_filter.frame_restoration_type);
    OFF(DXVA_PicParams_AV1, loop_filter.log2_restoration_unit_size);
    OFF(DXVA_PicParams_AV1, quantization.ControlFlags);
    OFF(DXVA_PicParams_AV1, quantization.base_qindex);
    OFF(DXVA_PicParams_AV1, quantization.qm_y);
    OFF(DXVA_PicParams_AV1, cdef.ControlFlags);
    OFF(DXVA_PicParams_AV1, cdef.y_strengths);
    OFF(DXVA_PicParams_AV1, cdef.uv_strengths);
    OFF(DXVA_PicParams_AV1, interp_filter);
    OFF(DXVA_PicParams_AV1, segmentation.ControlFlags);
    OFF(DXVA_PicParams_AV1, segmentation.feature_mask);
    OFF(DXVA_PicParams_AV1, segmentation.feature_data);
    OFF(DXVA_PicParams_AV1, film_grain.ControlFlags);
    OFF(DXVA_PicParams_AV1, film_grain.grain_seed);
    OFF(DXVA_PicParams_AV1, film_grain.scaling_points_y);
    OFF(DXVA_PicParams_AV1, film_grain.num_y_points);
    OFF(DXVA_PicParams_AV1, film_grain.scaling_points_cb);
    OFF(DXVA_PicParams_AV1, film_grain.num_cb_points);
    OFF(DXVA_PicParams_AV1, film_grain.scaling_points_cr);
    OFF(DXVA_PicParams_AV1, film_grain.num_cr_points);
    OFF(DXVA_PicParams_AV1, film_grain.ar_coeffs_y);
    OFF(DXVA_PicParams_AV1, film_grain.ar_coeffs_cb);
    OFF(DXVA_PicParams_AV1, film_grain.ar_coeffs_cr);
    OFF(DXVA_PicParams_AV1, film_grain.cb_mult);
    OFF(DXVA_PicParams_AV1, film_grain.cb_luma_mult);
    OFF(DXVA_PicParams_AV1, film_grain.cr_mult);
    OFF(DXVA_PicParams_AV1, film_grain.cr_luma_mult);
    OFF(DXVA_PicParams_AV1, film_grain.cb_offset);
    OFF(DXVA_PicParams_AV1, film_grain.cr_offset);
    OFF(DXVA_PicParams_AV1, StatusReportFeedbackNumber);

    SIZE(DXVA_Tile_AV1);
    OFF(DXVA_Tile_AV1, DataSize);
    OFF(DXVA_Tile_AV1, row);
    OFF(DXVA_Tile_AV1, column);
    OFF(DXVA_Tile_AV1, anchor_frame);

    SIZE(DXVA_PicParams_HEVC);
    OFF(DXVA_PicParams_HEVC, wFormatAndSequenceInfoFlags);
    OFF(DXVA_PicParams_HEVC, CurrPic);
    OFF(DXVA_PicParams_HEVC, init_qp_minus26);
    OFF(DXVA_PicParams_HEVC, wNumBitsForShortTermRPSInSlice);
    OFF(DXVA_PicParams_HEVC, dwCodingParamToolFlags);
    OFF(DXVA_PicParams_HEVC, dwCodingSettingPicturePropertyFlags);
    OFF(DXVA_PicParams_HEVC, pps_cb_qp_offset);
    OFF(DXVA_PicParams_HEVC, column_width_minus1);
    OFF(DXVA_PicParams_HEVC, row_height_minus1);
    OFF(DXVA_PicParams_HEVC, diff_cu_qp_delta_depth);
    OFF(DXVA_PicParams_HEVC, CurrPicOrderCntVal);
    OFF(DXVA_PicParams_HEVC, RefPicList);
    OFF(DXVA_PicParams_HEVC, PicOrderCntValList);
    OFF(DXVA_PicParams_HEVC, RefPicSetStCurrBefore);
    OFF(DXVA_PicParams_HEVC, RefPicSetStCurrAfter);
    OFF(DXVA_PicParams_HEVC, RefPicSetLtCurr);
    OFF(DXVA_PicParams_HEVC, StatusReportFeedbackNumber);

    SIZE(DXVA_PicParams_HEVC_RangeExt);
    OFF(DXVA_PicParams_HEVC_RangeExt, dwRangeExtensionFlags);
    OFF(DXVA_PicParams_HEVC_RangeExt, diff_cu_chroma_qp_offset_depth);
    OFF(DXVA_PicParams_HEVC_RangeExt, log2_sao_offset_scale_luma);
    OFF(DXVA_PicParams_HEVC_RangeExt, log2_max_transform_skip_block_size_minus2);
    OFF(DXVA_PicParams_HEVC_RangeExt, cb_qp_offset_list);
    OFF(DXVA_PicParams_HEVC_RangeExt, chroma_qp_offset_list_len_minus1);

    SIZE(DXVA_Qmatrix_HEVC);
    OFF(DXVA_Qmatrix_HEVC, ucScalingLists3);
    OFF(DXVA_Qmatrix_HEVC, ucScalingListDCCoefSizeID2);
    OFF(DXVA_Qmatrix_HEVC, ucScalingListDCCoefSizeID3);

    SIZE(DXVA_PicParams_H264);
    OFF(DXVA_PicParams_H264, CurrPic);
    OFF(DXVA_PicParams_H264, wBitFields);
    OFF(DXVA_PicParams_H264, Reserved16Bits);
    OFF(DXVA_PicParams_H264, StatusReportFeedbackNumber);
    OFF(DXVA_PicParams_H264, RefFrameList);
    OFF(DXVA_PicParams_H264, CurrFieldOrderCnt);
    OFF(DXVA_PicParams_H264, FieldOrderCntList);
    OFF(DXVA_PicParams_H264, pic_init_qs_minus26);
    OFF(DXVA_PicParams_H264, ContinuationFlag);
    OFF(DXVA_PicParams_H264, FrameNumList);
    OFF(DXVA_PicParams_H264, UsedForReferenceFlags);
    OFF(DXVA_PicParams_H264, frame_num);
    OFF(DXVA_PicParams_H264, direct_8x8_inference_flag);
    OFF(DXVA_PicParams_H264, slice_group_map_type);
    OFF(DXVA_PicParams_H264, SliceGroupMap);

    SIZE(DXVA_Qmatrix_H264);
    OFF(DXVA_Qmatrix_H264, bScalingLists8x8);

    SIZE(DXVA_Slice_H264_Short);
    OFF(DXVA_Slice_H264_Short, SliceBytesInBuffer);
    OFF(DXVA_Slice_H264_Short, wBadSliceChopping);
    SIZE(DXVA_Slice_HEVC_Short);
    return 0;
}
