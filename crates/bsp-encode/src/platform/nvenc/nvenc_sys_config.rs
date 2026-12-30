//! NVENC FFI, part two: the encoder configuration (rate control, the AV1, HEVC and H.264 codec
//! configs, the config union, the preset query, the initialize and the reconfigure parameters),
//! transcribed from `vendor/nvenc/nvEncodeAPI.h` under the rules in `nvenc_sys`.

use std::ffi::c_void;

use super::nvenc_sys::{Guid, Zeroable};

/// `NV_ENC_QP`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct NvEncQp {
    pub _inter_p: u32,
    pub _inter_b: u32,
    pub _intra: u32,
}

// NV_ENC_RC_PARAMS bit fields (the word `NvEncRcParams::flags`).
pub(crate) const BSP_ENABLE_AQ: u32 = 1 << 3;
pub(crate) const BSP_ENABLE_LOOKAHEAD: u32 = 1 << 5;
pub(crate) const BSP_ENABLE_TEMPORAL_AQ: u32 = 1 << 8;
pub(crate) const BSP_ENABLE_EXT_LOOKAHEAD: u32 = 1 << 16;

/// `NV_ENC_RC_PARAMS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct NvEncRcParams {
    pub _version: u32,
    pub rate_control_mode: u32,
    pub _const_qp: NvEncQp,
    pub average_bit_rate: u32,
    pub max_bit_rate: u32,
    pub _vbv_buffer_size: u32,
    pub _vbv_initial_delay: u32,
    /// `enableMinQP` (bit 0) to `reservedBitFields` (bits 17 to 31); masks `RC_*`.
    pub flags: u32,
    pub _min_qp: NvEncQp,
    pub _max_qp: NvEncQp,
    pub _initial_rc_qp: NvEncQp,
    pub _temporal_layer_idx_mask: u32,
    pub _temporal_layer_qp: [u8; 8],
    pub target_quality: u8,
    pub target_quality_lsb: u8,
    pub lookahead_depth: u16,
    pub _low_delay_key_frame_scale: u8,
    pub _y_dc_qp_index_offset: i8,
    pub _u_dc_qp_index_offset: i8,
    pub _v_dc_qp_index_offset: i8,
    pub qp_map_mode: u32,
    pub multi_pass: u32,
    pub _alpha_layer_bitrate_ratio: u32,
    pub _cb_qp_index_offset: i8,
    pub _cr_qp_index_offset: i8,
    pub _reserved2: u16,
    pub lookahead_level: u32,
    pub _view_bitrate_ratios: [u8; 7],
    pub _reserved3: u8,
    pub _reserved1: u32,
}

// NV_ENC_CONFIG_AV1 bit fields (the word `NvEncConfigAv1::flags`).
pub(crate) const AV1_OUTPUT_ANNEXB_FORMAT: u32 = 1 << 0;
pub(crate) const AV1_DISABLE_SEQ_HDR: u32 = 1 << 4;
pub(crate) const AV1_REPEAT_SEQ_HDR: u32 = 1 << 5;
pub(crate) const AV1_ENABLE_INTRA_REFRESH: u32 = 1 << 6;
/// `chromaFormatIDC`, two bits: 1 is 4:2:0.
pub(crate) const AV1_CHROMA_FORMAT_IDC_SHIFT: u32 = 7;
pub(crate) const AV1_CHROMA_FORMAT_IDC_MASK: u32 = 0b11 << AV1_CHROMA_FORMAT_IDC_SHIFT;
pub(crate) const AV1_ENABLE_LTR: u32 = 1 << 12;

/// `NV_ENC_CONFIG_AV1`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct NvEncConfigAv1 {
    pub level: u32,
    pub tier: u32,
    pub _min_part_size: u32,
    pub _max_part_size: u32,
    /// `outputAnnexBFormat` (bit 0) to `reserved` (bits 18 to 31); masks `AV1_*`.
    pub flags: u32,
    pub idr_period: u32,
    pub _intra_refresh_period: u32,
    pub _intra_refresh_cnt: u32,
    pub _max_num_ref_frames_in_dpb: u32,
    pub _num_tile_columns: u32,
    pub _num_tile_rows: u32,
    pub _reserved2: u32,
    pub _tile_widths: *mut u32,
    pub _tile_heights: *mut u32,
    pub _max_temporal_layers_minus1: u32,
    pub color_primaries: u32,
    pub transfer_characteristics: u32,
    pub matrix_coefficients: u32,
    pub color_range: u32,
    pub _chroma_sample_position: u32,
    pub use_b_frames_as_ref: u32,
    pub _film_grain_params: *mut c_void,
    pub _num_fwd_refs: u32,
    pub _num_bwd_refs: u32,
    pub output_bit_depth: u32,
    pub input_bit_depth: u32,
    pub _ltr_num_frames: u32,
    pub _num_temporal_layers: u32,
    pub _tf_level: u32,
    pub _reserved1: [u32; 230],
    pub _reserved3: [*mut c_void; 62],
}

/// `NV_ENC_CONFIG_H264_VUI_PARAMETERS`, which is `NV_ENC_CONFIG_HEVC_VUI_PARAMETERS` too.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct NvEncConfigVui {
    pub _overscan_info_present_flag: u32,
    pub _overscan_info: u32,
    pub video_signal_type_present_flag: u32,
    pub video_format: u32,
    pub video_full_range_flag: u32,
    pub colour_description_present_flag: u32,
    pub colour_primaries: u32,
    pub transfer_characteristics: u32,
    pub colour_matrix: u32,
    pub _chroma_sample_location_flag: u32,
    pub _chroma_sample_location_top: u32,
    pub _chroma_sample_location_bot: u32,
    pub _bitstream_restriction_flag: u32,
    pub _timing_info_present_flag: u32,
    pub _num_unit_in_ticks: u32,
    pub _time_scale: u32,
    pub _reserved: [u32; 12],
}

// NV_ENC_CONFIG_H264 bit fields (the word `NvEncConfigH264::flags`).
pub(crate) const H264_ENABLE_TEMPORAL_SVC: u32 = 1 << 0;
pub(crate) const H264_HIERARCHICAL_P_FRAMES: u32 = 1 << 2;
pub(crate) const H264_HIERARCHICAL_B_FRAMES: u32 = 1 << 3;
pub(crate) const H264_OUTPUT_BUFFERING_PERIOD_SEI: u32 = 1 << 4;
pub(crate) const H264_OUTPUT_PICTURE_TIMING_SEI: u32 = 1 << 5;
pub(crate) const H264_OUTPUT_AUD: u32 = 1 << 6;
pub(crate) const H264_DISABLE_SPSPPS: u32 = 1 << 7;
pub(crate) const H264_ENABLE_INTRA_REFRESH: u32 = 1 << 10;
pub(crate) const H264_REPEAT_SPSPPS: u32 = 1 << 12;
pub(crate) const H264_ENABLE_LTR: u32 = 1 << 14;
pub(crate) const H264_ENABLE_FILLER_DATA_INSERTION: u32 = 1 << 17;

/// `NV_ENC_CONFIG_H264`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct NvEncConfigH264 {
    /// `enableTemporalSVC` (bit 0) to `reservedBitFields` (bits 22 to 31); masks `H264_*`.
    pub flags: u32,
    pub level: u32,
    pub idr_period: u32,
    pub _separate_colour_plane_flag: u32,
    pub _disable_deblocking_filter_idc: u32,
    pub _num_temporal_layers: u32,
    pub _sps_id: u32,
    pub _pps_id: u32,
    pub _adaptive_transform_mode: u32,
    pub _fmo_mode: u32,
    pub _bdirect_mode: u32,
    pub _entropy_coding_mode: u32,
    pub _stereo_mode: u32,
    pub _intra_refresh_period: u32,
    pub _intra_refresh_cnt: u32,
    pub _max_num_ref_frames: u32,
    pub slice_mode: u32,
    pub slice_mode_data: u32,
    pub vui: NvEncConfigVui,
    pub _ltr_num_frames: u32,
    pub _ltr_trust_mode: u32,
    pub chroma_format_idc: u32,
    pub _max_temporal_layers: u32,
    pub use_b_frames_as_ref: u32,
    pub _num_ref_l0: u32,
    pub _num_ref_l1: u32,
    pub output_bit_depth: u32,
    pub input_bit_depth: u32,
    pub _tf_level: u32,
    pub _reserved1: [u32; 264],
    pub _reserved2: [*mut c_void; 64],
}

// NV_ENC_CONFIG_HEVC bit fields (the word `NvEncConfigHevc::flags`).
pub(crate) const HEVC_OUTPUT_BUFFERING_PERIOD_SEI: u32 = 1 << 2;
pub(crate) const HEVC_OUTPUT_PICTURE_TIMING_SEI: u32 = 1 << 3;
pub(crate) const HEVC_OUTPUT_AUD: u32 = 1 << 4;
pub(crate) const HEVC_ENABLE_LTR: u32 = 1 << 5;
pub(crate) const HEVC_DISABLE_SPSPPS: u32 = 1 << 6;
pub(crate) const HEVC_REPEAT_SPSPPS: u32 = 1 << 7;
pub(crate) const HEVC_ENABLE_INTRA_REFRESH: u32 = 1 << 8;
/// `chromaFormatIDC`, two bits: 1 is 4:2:0.
pub(crate) const HEVC_CHROMA_FORMAT_IDC_SHIFT: u32 = 9;
pub(crate) const HEVC_CHROMA_FORMAT_IDC_MASK: u32 = 0b11 << HEVC_CHROMA_FORMAT_IDC_SHIFT;
pub(crate) const HEVC_ENABLE_FILLER_DATA_INSERTION: u32 = 1 << 14;
pub(crate) const HEVC_ENABLE_ALPHA_LAYER_ENCODING: u32 = 1 << 16;
pub(crate) const HEVC_ENABLE_TEMPORAL_SVC: u32 = 1 << 20;

/// `NV_ENC_CONFIG_HEVC`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct NvEncConfigHevc {
    pub level: u32,
    pub tier: u32,
    pub _min_cu_size: u32,
    pub _max_cu_size: u32,
    /// `useConstrainedIntraPred` (bit 0) to `reserved` (bits 27 to 31); masks `HEVC_*`.
    pub flags: u32,
    pub idr_period: u32,
    pub _intra_refresh_period: u32,
    pub _intra_refresh_cnt: u32,
    pub _max_num_ref_frames_in_dpb: u32,
    pub _ltr_num_frames: u32,
    pub _vps_id: u32,
    pub _sps_id: u32,
    pub _pps_id: u32,
    pub slice_mode: u32,
    pub slice_mode_data: u32,
    pub _max_temporal_layers_minus1: u32,
    pub vui: NvEncConfigVui,
    pub _ltr_trust_mode: u32,
    pub use_b_frames_as_ref: u32,
    pub _num_ref_l0: u32,
    pub _num_ref_l1: u32,
    pub _tf_level: u32,
    pub _disable_deblocking_filter_idc: u32,
    pub output_bit_depth: u32,
    pub input_bit_depth: u32,
    pub _num_temporal_layers: u32,
    pub _num_views: u32,
    pub _reserved1: [u32; 208],
    pub _reserved2: [*mut c_void; 64],
}

/// `NV_ENC_CODEC_CONFIG`: the three codec members bsp-encode fills and the header's reserved
/// array. The H.264 config is the union's largest member (1792 bytes in the layout fixture).
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) union NvEncCodecConfig {
    pub h264_config: NvEncConfigH264,
    pub hevc_config: NvEncConfigHevc,
    pub av1_config: NvEncConfigAv1,
    pub _reserved: [u32; 320],
}

/// `NV_ENC_CONFIG`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct NvEncConfig {
    pub version: u32,
    pub profile_guid: Guid,
    pub gop_length: u32,
    pub frame_interval_p: i32,
    pub _mono_chrome_encoding: u32,
    pub _frame_field_mode: u32,
    pub _mv_precision: u32,
    pub rc_params: NvEncRcParams,
    pub encode_codec_config: NvEncCodecConfig,
    pub _reserved: [u32; 278],
    pub _reserved2: [*mut c_void; 64],
}

impl NvEncConfig {
    /// The AV1 member of the codec union: the config of a session opened for AV1.
    pub(crate) fn av1_mut(&mut self) -> &mut NvEncConfigAv1 {
        // SAFETY: every member of the union is integers and raw pointers, for which any bit
        // pattern is valid; the caller picks the member of the session's codec (`setup`).
        unsafe { &mut self.encode_codec_config.av1_config }
    }

    /// The HEVC member of the codec union: the config of a session opened for HEVC.
    pub(crate) fn hevc_mut(&mut self) -> &mut NvEncConfigHevc {
        // SAFETY: as in `av1_mut`.
        unsafe { &mut self.encode_codec_config.hevc_config }
    }

    /// The H.264 member of the codec union: the config of a session opened for H.264.
    pub(crate) fn h264_mut(&mut self) -> &mut NvEncConfigH264 {
        // SAFETY: as in `av1_mut`.
        unsafe { &mut self.encode_codec_config.h264_config }
    }
}

/// `NV_ENC_PRESET_CONFIG`.
#[repr(C)]
pub(crate) struct NvEncPresetConfig {
    pub version: u32,
    pub _reserved: u32,
    pub preset_cfg: NvEncConfig,
    pub _reserved1: [u32; 256],
    pub _reserved2: [*mut c_void; 64],
}

/// `NVENC_EXTERNAL_ME_HINT_COUNTS_PER_BLOCKTYPE`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct NvencExternalMeHintCountsPerBlocktype {
    /// `numCandsPerBlk16x16` (bits 0 to 3) to `reserved` (bits 24 to 31).
    pub _flags: u32,
    pub _reserved1: [u32; 3],
}

/// `NV_ENC_INITIALIZE_PARAMS`.
#[repr(C)]
pub(crate) struct NvEncInitializeParams {
    pub version: u32,
    pub encode_guid: Guid,
    pub preset_guid: Guid,
    pub encode_width: u32,
    pub encode_height: u32,
    pub dar_width: u32,
    pub dar_height: u32,
    pub frame_rate_num: u32,
    pub frame_rate_den: u32,
    pub enable_encode_async: u32,
    pub enable_ptd: u32,
    /// `reportSliceOffsets` (bit 0) to `reservedBitFields` (bits 13 to 31); all stay 0
    /// (`splitEncodeMode` 0 is `NV_ENC_SPLIT_AUTO_MODE`).
    pub _flags: u32,
    pub _priv_data_size: u32,
    pub _reserved: u32,
    pub _priv_data: *mut c_void,
    pub encode_config: *mut NvEncConfig,
    pub _max_encode_width: u32,
    pub _max_encode_height: u32,
    pub _max_me_hint_counts_per_block: [NvencExternalMeHintCountsPerBlocktype; 2],
    pub tuning_info: u32,
    pub _buffer_format: u32,
    pub _num_state_buffers: u32,
    pub _output_stats_level: u32,
    pub _reserved1: [u32; 284],
    pub _reserved2: [*mut c_void; 64],
}

/// `NV_ENC_RECONFIGURE_PARAMS`.
#[repr(C)]
pub(crate) struct NvEncReconfigureParams {
    pub version: u32,
    pub _reserved: u32,
    pub re_init_encode_params: NvEncInitializeParams,
    /// `resetEncoder` (bit 0), `forceIDR` (bit 1) and `reserved1` (bits 2 to 31); masks
    /// `RECONFIGURE_*`.
    pub flags: u32,
    pub _reserved2: u32,
}

// NV_ENC_RECONFIGURE_PARAMS bit fields (the word `NvEncReconfigureParams::flags`).
pub(crate) const RECONFIGURE_RESET_ENCODER: u32 = 1 << 0;
pub(crate) const RECONFIGURE_FORCE_IDR: u32 = 1 << 1;

// SAFETY: integers, raw pointers, `Guid` and unions of those only.
unsafe impl Zeroable for NvEncPresetConfig {}
// SAFETY: integers, raw pointers and `Guid` only.
unsafe impl Zeroable for NvEncInitializeParams {}
// SAFETY: integers, raw pointers and `Guid` only.
unsafe impl Zeroable for NvEncReconfigureParams {}
