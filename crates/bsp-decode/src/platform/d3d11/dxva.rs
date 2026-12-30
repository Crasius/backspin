//! What a graphics card's decoder is told about a picture, in the layout Windows' decoder
//! interface takes (`dxva.h` of the Windows SDK 10.0.26100.0, packed to one byte; the `windows`
//! crate does not hold these structures).
//!
//! - **Bit fields** stand here as the whole number their union has beside them, the first field in
//!   the lowest bit; `crate::stream` fills them.
//! - **The layout** is held against a C compiler's by `layout_tests`
//!   (`tests/d3d11/dxva_layout.txt`).
#![expect(unsafe_code, reason = "plain structures are handed to the driver as their bytes")]

/// A structure the driver reads as bytes.
///
/// # Safety
///
/// Only for `repr(C, packed)` structures of integers, of arrays of them and of other such
/// structures: no padding, every bit pattern valid, all zeros among them.
pub(crate) unsafe trait Plain: Copy {
    fn zeroed() -> Self {
        // SAFETY: all zeros is a valid value of the implementor (the trait's contract).
        unsafe { std::mem::zeroed() }
    }
}

/// The bytes of `values`.
pub(crate) fn bytes<T: Plain>(values: &[T]) -> &[u8] {
    // SAFETY: the implementor has no padding (the trait's contract), so all of the slice's memory
    // is initialised; the length is the slice's own in bytes, and the borrow lasts as long.
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), std::mem::size_of_val(values)) }
}

macro_rules! plain {
    ($($(#[$doc:meta])* $name:ident { $($field:ident: $kind:ty,)* })*) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy)]
        #[repr(C, packed)]
        pub(crate) struct $name { $(pub $field: $kind,)* }

        // SAFETY: `repr(C, packed)` of integers, arrays of them and other structures of this
        // macro (the fields above).
        unsafe impl Plain for $name {}
    )*};
}

plain! {
    /// `DXVA_PicEntry_AV1`: one of the seven references of a frame.
    Av1Reference {
        width: u32,
        height: u32,
        wmmat: [i32; 6],
        global_motion_flags: u8,
        index: u8,
        reserved: u16,
    }

    /// `film_grain` of `DXVA_PicParams_AV1`.
    Av1Grain {
        flags: u16,
        seed: u16,
        points_y: [[u8; 2]; 14],
        num_y_points: u8,
        points_cb: [[u8; 2]; 10],
        num_cb_points: u8,
        points_cr: [[u8; 2]; 10],
        num_cr_points: u8,
        ar_coeffs_y: [u8; 24],
        ar_coeffs_cb: [u8; 25],
        ar_coeffs_cr: [u8; 25],
        cb_mult: u8,
        cb_luma_mult: u8,
        cr_mult: u8,
        cr_luma_mult: u8,
        reserved: u8,
        cb_offset: u16,
        cr_offset: u16,
    }

    /// `DXVA_PicParams_AV1`.
    Av1Parameters {
        width: u32,
        height: u32,
        max_width: u32,
        max_height: u32,
        curr_pic_texture_index: u8,
        superres_denom: u8,
        bitdepth: u8,
        seq_profile: u8,
        tile_cols: u8,
        tile_rows: u8,
        context_update_id: u16,
        tile_widths: [u16; 64],
        tile_heights: [u16; 64],
        coding_tool_flags: u32,
        format_flags: u8,
        primary_ref_frame: u8,
        order_hint: u8,
        order_hint_bits: u8,
        frame_refs: [Av1Reference; 7],
        ref_frame_map_texture_index: [u8; 8],
        filter_level: [u8; 2],
        filter_level_u: u8,
        filter_level_v: u8,
        sharpness_level: u8,
        loop_filter_flags: u8,
        ref_deltas: [i8; 8],
        mode_deltas: [i8; 2],
        delta_lf_res: u8,
        frame_restoration_type: [u8; 3],
        log2_restoration_unit_size: [u16; 3],
        loop_filter_reserved: u16,
        quantization_flags: u8,
        base_qindex: u8,
        y_dc_delta_q: i8,
        u_dc_delta_q: i8,
        v_dc_delta_q: i8,
        u_ac_delta_q: i8,
        v_ac_delta_q: i8,
        qm_y: u8,
        qm_u: u8,
        qm_v: u8,
        quantization_reserved: u16,
        cdef_flags: u8,
        y_strengths: [u8; 8],
        uv_strengths: [u8; 8],
        interp_filter: u8,
        segmentation_flags: u8,
        segmentation_reserved: [u8; 3],
        feature_mask: [u8; 8],
        feature_data: [[i16; 8]; 8],
        film_grain: Av1Grain,
        reserved: u32,
        status_report_feedback_number: u32,
    }

    /// `DXVA_Tile_AV1`.
    Av1Tile {
        data_offset: u32,
        data_size: u32,
        row: u16,
        column: u16,
        reserved: u16,
        anchor_frame: u8,
        reserved_8: u8,
    }

    /// `DXVA_PicParams_HEVC`.
    HevcParameters {
        pic_width_in_min_cbs: u16,
        pic_height_in_min_cbs: u16,
        format_flags: u16,
        curr_pic: u8,
        max_dec_pic_buffering_minus1: u8,
        log2_min_cb_minus3: u8,
        log2_diff_cb: u8,
        log2_min_tb_minus2: u8,
        log2_diff_tb: u8,
        transform_depth_inter: u8,
        transform_depth_intra: u8,
        num_short_term_sets: u8,
        num_long_term_pics_sps: u8,
        num_ref_idx_l0_minus1: u8,
        num_ref_idx_l1_minus1: u8,
        init_qp_minus26: i8,
        num_delta_pocs_of_ref_rps: u8,
        num_bits_for_short_term_set: u16,
        reserved_2: u16,
        coding_tool_flags: u32,
        picture_flags: u32,
        cb_qp_offset: i8,
        cr_qp_offset: i8,
        num_tile_columns_minus1: u8,
        num_tile_rows_minus1: u8,
        column_width_minus1: [u16; 19],
        row_height_minus1: [u16; 21],
        diff_cu_qp_delta_depth: u8,
        beta_offset_div2: i8,
        tc_offset_div2: i8,
        log2_parallel_merge_level_minus2: u8,
        curr_pic_order_cnt: i32,
        ref_pics: [u8; 15],
        reserved_5: u8,
        pic_order_cnts: [i32; 15],
        st_curr_before: [u8; 8],
        st_curr_after: [u8; 8],
        lt_curr: [u8; 8],
        reserved_6: u16,
        reserved_7: u16,
        status_report_feedback_number: u32,
    }

    /// `DXVA_PicParams_HEVC_RangeExt`.
    HevcRangeParameters {
        params: HevcParameters,
        range_flags: u16,
        diff_cu_chroma_qp_offset_depth: u8,
        log2_sao_offset_scale_luma: u8,
        log2_sao_offset_scale_chroma: u8,
        log2_max_transform_skip_size_minus2: u8,
        cb_qp_offset_list: [i8; 6],
        cr_qp_offset_list: [i8; 6],
        chroma_qp_offset_list_len_minus1: u8,
        reserved_9: u16,
    }

    /// `DXVA_Qmatrix_HEVC`.
    HevcMatrices {
        four: [[u8; 16]; 6],
        eight: [[u8; 64]; 6],
        sixteen: [[u8; 64]; 6],
        thirty_two: [[u8; 64]; 2],
        sixteen_dc: [u8; 6],
        thirty_two_dc: [u8; 2],
    }

    /// `DXVA_PicParams_H264`.
    H264Parameters {
        width_mbs_minus1: u16,
        height_mbs_minus1: u16,
        curr_pic: u8,
        num_ref_frames: u8,
        bit_fields: u16,
        bit_depth_luma_minus8: u8,
        bit_depth_chroma_minus8: u8,
        reserved_16: u16,
        status_report_feedback_number: u32,
        ref_frames: [u8; 16],
        curr_field_order_cnt: [i32; 2],
        field_order_cnts: [[i32; 2]; 16],
        pic_init_qs_minus26: i8,
        chroma_qp_index_offset: i8,
        second_chroma_qp_index_offset: i8,
        continuation_flag: u8,
        pic_init_qp_minus26: i8,
        num_ref_idx_l0_minus1: u8,
        num_ref_idx_l1_minus1: u8,
        reserved_8_a: u8,
        frame_nums: [u16; 16],
        used_for_reference_flags: u32,
        non_existing_frame_flags: u16,
        frame_num: u16,
        log2_max_frame_num_minus4: u8,
        pic_order_cnt_type: u8,
        log2_max_poc_lsb_minus4: u8,
        delta_pic_order_always_zero_flag: u8,
        direct_8x8_inference_flag: u8,
        entropy_coding_mode_flag: u8,
        pic_order_present_flag: u8,
        num_slice_groups_minus1: u8,
        slice_group_map_type: u8,
        deblocking_filter_control_present_flag: u8,
        redundant_pic_cnt_present_flag: u8,
        reserved_8_b: u8,
        slice_group_change_rate_minus1: u16,
        slice_group_map: [u8; 810],
    }

    /// `DXVA_Qmatrix_H264`.
    H264Matrices {
        four: [[u8; 16]; 6],
        eight: [[u8; 64]; 2],
    }

    /// `DXVA_Slice_H264_Short` and `DXVA_Slice_HEVC_Short`, which are the same.
    ShortSlice {
        location: u32,
        bytes: u32,
        bad_chopping: u16,
    }
}
