//! NVENC FFI, part three: the per-resource and per-frame structs (register, map, bitstream
//! buffer, picture parameters, bitstream lock), transcribed from `vendor/nvenc/nvEncodeAPI.h`
//! under the rules in `nvenc_sys`.

use std::ffi::c_void;

use super::nvenc_sys::Zeroable;
use super::nvenc_sys_config::NvencExternalMeHintCountsPerBlocktype;

/// `NV_ENC_REGISTER_RESOURCE`.
#[repr(C)]
pub(crate) struct NvEncRegisterResource {
    pub version: u32,
    pub resource_type: u32,
    pub width: u32,
    pub height: u32,
    pub pitch: u32,
    pub sub_resource_index: u32,
    pub resource_to_register: *mut c_void,
    pub registered_resource: *mut c_void,
    pub buffer_format: u32,
    pub buffer_usage: u32,
    pub _p_input_fence_point: *mut c_void,
    pub _chroma_offset: [u32; 2],
    pub _chroma_offset_in: [u32; 2],
    pub _reserved1: [u32; 244],
    pub _reserved2: [*mut c_void; 61],
}

/// `NV_ENC_MAP_INPUT_RESOURCE`.
#[repr(C)]
pub(crate) struct NvEncMapInputResource {
    pub version: u32,
    pub _sub_resource_index: u32,
    pub _input_resource: *mut c_void,
    pub registered_resource: *mut c_void,
    pub mapped_resource: *mut c_void,
    pub mapped_buffer_fmt: u32,
    pub _reserved1: [u32; 251],
    pub _reserved2: [*mut c_void; 63],
}

/// `NV_ENC_CREATE_BITSTREAM_BUFFER`.
#[repr(C)]
pub(crate) struct NvEncCreateBitstreamBuffer {
    pub version: u32,
    pub _size: u32,
    pub _memory_heap: u32,
    pub _reserved: u32,
    pub bitstream_buffer: *mut c_void,
    pub _bitstream_buffer_ptr: *mut c_void,
    pub _reserved1: [u32; 58],
    pub _reserved2: [*mut c_void; 64],
}

/// `NV_ENC_CODEC_PIC_PARAMS`: never touched (the picture type decision is NVENC's, `enablePTD`),
/// so opaque zeroed bytes of the union's size and pointer alignment.
#[repr(C)]
pub(crate) struct NvEncCodecPicParams {
    pub _opaque: [u64; 193],
}

/// `NV_ENC_PIC_PARAMS`.
#[repr(C)]
pub(crate) struct NvEncPicParams {
    pub version: u32,
    pub input_width: u32,
    pub input_height: u32,
    pub input_pitch: u32,
    pub encode_pic_flags: u32,
    pub frame_idx: u32,
    pub input_time_stamp: u64,
    pub input_duration: u64,
    pub input_buffer: *mut c_void,
    pub output_bitstream: *mut c_void,
    pub completion_event: *mut c_void,
    pub buffer_fmt: u32,
    pub picture_struct: u32,
    pub _picture_type: u32,
    pub _codec_pic_params: NvEncCodecPicParams,
    pub _me_hint_counts_per_block: [NvencExternalMeHintCountsPerBlocktype; 2],
    pub _me_external_hints: *mut c_void,
    pub _reserved2: [u32; 7],
    pub _reserved5: [*mut c_void; 2],
    pub qp_delta_map: *mut i8,
    pub qp_delta_map_size: u32,
    pub _reserved_bit_fields: u32,
    pub _me_hint_ref_pic_dist: [u16; 2],
    pub _diff_pic_num_hint: i32,
    pub _alpha_buffer: *mut c_void,
    pub _me_external_sb_hints: *mut c_void,
    pub _me_sb_hints_count: u32,
    pub _state_buffer_idx: u32,
    pub _output_recon_buffer: *mut c_void,
    pub _reserved3: [u32; 284],
    pub _reserved6: [*mut c_void; 57],
}

// NV_ENC_LOCK_BITSTREAM bit fields (the word `NvEncLockBitstream::flags`).
pub(crate) const LOCK_DO_NOT_WAIT: u32 = 1 << 0;

/// `NV_ENC_LOCK_BITSTREAM`.
#[repr(C)]
pub(crate) struct NvEncLockBitstream {
    pub version: u32,
    /// `doNotWait` (bit 0), `ltrFrame` (bit 1), `getRCStats` (bit 2); masks `LOCK_*`.
    pub flags: u32,
    pub output_bitstream: *mut c_void,
    pub _slice_offsets: *mut u32,
    pub _frame_idx: u32,
    pub _hw_encode_status: u32,
    pub _num_slices: u32,
    pub bitstream_size_in_bytes: u32,
    pub _output_time_stamp: u64,
    pub _output_duration: u64,
    pub bitstream_buffer_ptr: *mut c_void,
    pub picture_type: u32,
    pub _picture_struct: u32,
    pub _frame_avg_qp: u32,
    pub _frame_satd: u32,
    pub _ltr_frame_idx: u32,
    pub _ltr_frame_bitmap: u32,
    pub _temporal_id: u32,
    pub _intra_mb_count: u32,
    pub _inter_mb_count: u32,
    pub _average_mvx: i32,
    pub _average_mvy: i32,
    pub _alpha_layer_size_in_bytes: u32,
    pub _output_stats_ptr_size: u32,
    pub _reserved: u32,
    pub _output_stats_ptr: *mut c_void,
    pub _frame_idx_display: u32,
    pub _reserved1: [u32; 219],
    pub _reserved2: [*mut c_void; 63],
    pub _reserved_internal: [u32; 8],
}

// SAFETY: integers and raw pointers only.
unsafe impl Zeroable for NvEncRegisterResource {}
// SAFETY: integers and raw pointers only.
unsafe impl Zeroable for NvEncMapInputResource {}
// SAFETY: integers and raw pointers only.
unsafe impl Zeroable for NvEncCreateBitstreamBuffer {}
// SAFETY: integers and raw pointers only.
unsafe impl Zeroable for NvEncPicParams {}
// SAFETY: integers and raw pointers only.
unsafe impl Zeroable for NvEncLockBitstream {}
