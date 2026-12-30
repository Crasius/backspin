//! NVENC FFI, part one: versions, status codes, GUIDs, enum values, the session-level structs and
//! the function list, transcribed from `vendor/nvenc/nvEncodeAPI.h` (nv-codec-headers
//! `n13.1.15.0`, NVENC API 13.1). The config structs are in `nvenc_sys_config`, the per-frame
//! structs in `nvenc_sys_io`.
//!
//! Transcription rules (rule `rust`, RS-AGENT-05):
//! - Only the items bsp-encode calls are declared; every struct is complete, so its size and the
//!   offsets of its fields match the header.
//! - A C enum is a `u32` alias plus the header's constants for the values we use (MSVC enums are
//!   32-bit `int`; every value we use is non-negative).
//! - A run of bit fields is the `u32` word it occupies, with masks named after the header's fields.
//! - A union is the member we touch plus the header's reserved array, or opaque bytes of the
//!   header's size when we never touch it.
//! - A field Rust never reads or writes carries a leading underscore; the zeroed struct keeps it
//!   at the zero the header asks for.
//!
//! `layout_tests` compares every size, offset, bit position, constant and GUID declared here with
//! the C compiler's view of the header (`tests/fixtures/nvenc_layout.txt`, made by
//! `vendor/nvenc/layout_probe.c`). Regenerate the fixture whenever the header changes.

use std::ffi::{c_char, c_void};

use super::nvenc_sys_config::{NvEncInitializeParams, NvEncPresetConfig, NvEncReconfigureParams};
use super::nvenc_sys_io::{
    NvEncCreateBitstreamBuffer, NvEncLockBitstream, NvEncMapInputResource, NvEncPicParams,
    NvEncRegisterResource,
};

/// `NVENCSTATUS`.
pub(crate) type NvEncStatus = u32;

pub(crate) const NVENCAPI_MAJOR_VERSION: u32 = 13;
pub(crate) const NVENCAPI_MINOR_VERSION: u32 = 1;
pub(crate) const NVENCAPI_VERSION: u32 = NVENCAPI_MAJOR_VERSION | (NVENCAPI_MINOR_VERSION << 24);

/// `NVENCAPI_STRUCT_VERSION(ver)`.
const fn struct_version(ver: u32) -> u32 {
    NVENCAPI_VERSION | (ver << 16) | (0x7 << 28)
}

/// The `( 1u<<31 )` some struct versions add.
const VERSION_HIGH_BIT: u32 = 1 << 31;

pub(crate) const NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER: u32 = struct_version(1);
pub(crate) const NV_ENC_CAPS_PARAM_VER: u32 = struct_version(1);
pub(crate) const NV_ENC_EVENT_PARAMS_VER: u32 = struct_version(2);
pub(crate) const NV_ENC_SEQUENCE_PARAM_PAYLOAD_VER: u32 = struct_version(1);
pub(crate) const NV_ENCODE_API_FUNCTION_LIST_VER: u32 = struct_version(2);
pub(crate) const NV_ENC_CONFIG_VER: u32 = struct_version(9) | VERSION_HIGH_BIT;
pub(crate) const NV_ENC_PRESET_CONFIG_VER: u32 = struct_version(5) | VERSION_HIGH_BIT;
pub(crate) const NV_ENC_INITIALIZE_PARAMS_VER: u32 = struct_version(7) | VERSION_HIGH_BIT;
pub(crate) const NV_ENC_RECONFIGURE_PARAMS_VER: u32 = struct_version(2) | VERSION_HIGH_BIT;
pub(crate) const NV_ENC_REGISTER_RESOURCE_VER: u32 = struct_version(5);
pub(crate) const NV_ENC_MAP_INPUT_RESOURCE_VER: u32 = struct_version(4);
pub(crate) const NV_ENC_CREATE_BITSTREAM_BUFFER_VER: u32 = struct_version(1);
pub(crate) const NV_ENC_PIC_PARAMS_VER: u32 = struct_version(7) | VERSION_HIGH_BIT;
pub(crate) const NV_ENC_LOCK_BITSTREAM_VER: u32 = struct_version(2) | VERSION_HIGH_BIT;

/// `NV_MAX_SEQ_HDR_LEN`: the buffer size for `nvEncGetSequenceParams`.
pub(crate) const NV_MAX_SEQ_HDR_LEN: usize = 512;

// NVENCSTATUS values the code branches on; `super::status::STATUS_NAMES` names all of them.
pub(crate) const NV_ENC_SUCCESS: NvEncStatus = 0;
pub(crate) const NV_ENC_ERR_NO_ENCODE_DEVICE: NvEncStatus = 1;
pub(crate) const NV_ENC_ERR_UNSUPPORTED_DEVICE: NvEncStatus = 2;
pub(crate) const NV_ENC_ERR_OUT_OF_MEMORY: NvEncStatus = 10;
pub(crate) const NV_ENC_ERR_LOCK_BUSY: NvEncStatus = 13;
pub(crate) const NV_ENC_ERR_ENCODER_BUSY: NvEncStatus = 18;

// NV_ENC_DEVICE_TYPE, NV_ENC_INPUT_RESOURCE_TYPE, NV_ENC_BUFFER_USAGE.
pub(crate) const NV_ENC_DEVICE_TYPE_DIRECTX: u32 = 0;
pub(crate) const NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX: u32 = 0;
pub(crate) const NV_ENC_INPUT_IMAGE: u32 = 0;

// NV_ENC_BUFFER_FORMAT.
pub(crate) const NV_ENC_BUFFER_FORMAT_NV12: u32 = 0x0000_0001;
pub(crate) const NV_ENC_BUFFER_FORMAT_YUV420_10BIT: u32 = 0x0001_0000;
pub(crate) const NV_ENC_BUFFER_FORMAT_AYUV: u32 = 0x0400_0000;

// NV_ENC_PARAMS_RC_MODE.
pub(crate) const NV_ENC_PARAMS_RC_VBR: u32 = 1;
pub(crate) const NV_ENC_PARAMS_RC_CBR: u32 = 2;

// NV_ENC_QP_MAP_MODE.
pub(crate) const NV_ENC_QP_MAP_DISABLED: u32 = 0;
pub(crate) const NV_ENC_QP_MAP_DELTA: u32 = 2;

// NV_ENC_PIC_STRUCT, NV_ENC_PIC_TYPE, NV_ENC_PIC_FLAGS.
pub(crate) const NV_ENC_PIC_STRUCT_FRAME: u32 = 1;
pub(crate) const NV_ENC_PIC_TYPE_IDR: u32 = 3;
pub(crate) const NV_ENC_PIC_FLAG_FORCEIDR: u32 = 0x2;
pub(crate) const NV_ENC_PIC_FLAG_OUTPUT_SPSPPS: u32 = 0x4;
pub(crate) const NV_ENC_PIC_FLAG_EOS: u32 = 0x8;

// NV_ENC_TUNING_INFO, NV_ENC_LOOKAHEAD_LEVEL, NV_ENC_BFRAME_REF_MODE, NV_ENC_BIT_DEPTH.
pub(crate) const NV_ENC_TUNING_INFO_HIGH_QUALITY: u32 = 1;
pub(crate) const NV_ENC_LOOKAHEAD_LEVEL_0: u32 = 0;
pub(crate) const NV_ENC_BFRAME_REF_MODE_DISABLED: u32 = 0;
pub(crate) const NV_ENC_BIT_DEPTH_8: u32 = 8;
pub(crate) const NV_ENC_BIT_DEPTH_10: u32 = 10;

// NV_ENC_VUI_COLOR_PRIMARIES, NV_ENC_VUI_TRANSFER_CHARACTERISTIC, NV_ENC_VUI_MATRIX_COEFFS.
pub(crate) const NV_ENC_VUI_COLOR_PRIMARIES_BT709: u32 = 1;
pub(crate) const NV_ENC_VUI_COLOR_PRIMARIES_BT2020: u32 = 9;
pub(crate) const NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709: u32 = 1;
pub(crate) const NV_ENC_VUI_TRANSFER_CHARACTERISTIC_SMPTE2084: u32 = 16;
pub(crate) const NV_ENC_VUI_MATRIX_COEFFS_BT709: u32 = 1;
pub(crate) const NV_ENC_VUI_MATRIX_COEFFS_BT2020_NCL: u32 = 9;
/// `NV_ENC_VUI_VIDEO_FORMAT_UNSPECIFIED`: the analogue format of the source; a capture has none.
pub(crate) const NV_ENC_VUI_VIDEO_FORMAT_UNSPECIFIED: u32 = 5;
/// `NV_ENC_LEVEL_AUTOSELECT`: NVENC picks the H.264 or HEVC level.
pub(crate) const NV_ENC_LEVEL_AUTOSELECT: u32 = 0;

// NV_ENC_CAPS (an implicitly numbered enum; the layout test checks each value).
pub(crate) const NV_ENC_CAPS_WIDTH_MAX: u32 = 16;
pub(crate) const NV_ENC_CAPS_HEIGHT_MAX: u32 = 17;
pub(crate) const NV_ENC_CAPS_ASYNC_ENCODE_SUPPORT: u32 = 30;
pub(crate) const NV_ENC_CAPS_SUPPORT_YUV444_ENCODE: u32 = 33;
pub(crate) const NV_ENC_CAPS_SUPPORT_10BIT_ENCODE: u32 = 39;
pub(crate) const NV_ENC_CAPS_WIDTH_MIN: u32 = 45;
pub(crate) const NV_ENC_CAPS_HEIGHT_MIN: u32 = 46;

/// `GUID` (the Win32 layout the header uses on Windows).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

pub(crate) const NV_ENC_CODEC_H264_GUID: Guid = Guid {
    data1: 0x6bc8_2762,
    data2: 0x4e63,
    data3: 0x4ca4,
    data4: [0xaa, 0x85, 0x1e, 0x50, 0xf3, 0x21, 0xf6, 0xbf],
};
pub(crate) const NV_ENC_CODEC_HEVC_GUID: Guid = Guid {
    data1: 0x790c_dc88,
    data2: 0x4522,
    data3: 0x4d7b,
    data4: [0x94, 0x25, 0xbd, 0xa9, 0x97, 0x5f, 0x76, 0x03],
};
pub(crate) const NV_ENC_H264_PROFILE_HIGH_GUID: Guid = Guid {
    data1: 0xe7cb_c309,
    data2: 0x4f7a,
    data3: 0x4b89,
    data4: [0xaf, 0x2a, 0xd5, 0x37, 0xc9, 0x2b, 0xe3, 0x10],
};
pub(crate) const NV_ENC_HEVC_PROFILE_MAIN_GUID: Guid = Guid {
    data1: 0xb514_c39a,
    data2: 0xb55b,
    data3: 0x40fa,
    data4: [0x87, 0x8f, 0xf1, 0x25, 0x3b, 0x4d, 0xfd, 0xec],
};
pub(crate) const NV_ENC_HEVC_PROFILE_MAIN10_GUID: Guid = Guid {
    data1: 0xfa4d_2b6c,
    data2: 0x3a5b,
    data3: 0x411a,
    data4: [0x80, 0x18, 0x0a, 0x3f, 0x5e, 0x3c, 0x9b, 0xe5],
};
pub(crate) const NV_ENC_HEVC_PROFILE_FREXT_GUID: Guid = Guid {
    data1: 0x51ec_32b5,
    data2: 0x1b4c,
    data3: 0x453c,
    data4: [0x9c, 0xbd, 0xb6, 0x16, 0xbd, 0x62, 0x13, 0x41],
};
pub(crate) const NV_ENC_CODEC_AV1_GUID: Guid = Guid {
    data1: 0x0a35_2289,
    data2: 0x0aa7,
    data3: 0x4759,
    data4: [0x86, 0x2d, 0x5d, 0x15, 0xcd, 0x16, 0xd2, 0x54],
};
pub(crate) const NV_ENC_AV1_PROFILE_MAIN_GUID: Guid = Guid {
    data1: 0x5f2a_39f5,
    data2: 0xf14e,
    data3: 0x4f95,
    data4: [0x9a, 0x9e, 0xb7, 0x6d, 0x56, 0x8f, 0xcf, 0x97],
};
pub(crate) const NV_ENC_PRESET_P4_GUID: Guid = Guid {
    data1: 0x90a7_b826,
    data2: 0xdf06,
    data3: 0x4862,
    data4: [0xb9, 0xd2, 0xcd, 0x6d, 0x73, 0xa0, 0x86, 0x81],
};
// The presets the measurement compares (`choice`).
pub(crate) const NV_ENC_PRESET_P1_GUID: Guid = Guid {
    data1: 0xfc0a_8d3e,
    data2: 0x45f8,
    data3: 0x4cf8,
    data4: [0x80, 0xc7, 0x29, 0x88, 0x71, 0x59, 0x0e, 0xbf],
};
pub(crate) const NV_ENC_PRESET_P2_GUID: Guid = Guid {
    data1: 0xf581_cfb8,
    data2: 0x88d6,
    data3: 0x4381,
    data4: [0x93, 0xf0, 0xdf, 0x13, 0xf9, 0xc2, 0x7d, 0xab],
};
pub(crate) const NV_ENC_PRESET_P3_GUID: Guid = Guid {
    data1: 0x3685_0110,
    data2: 0x3a07,
    data3: 0x441f,
    data4: [0x94, 0xd5, 0x36, 0x70, 0x63, 0x1f, 0x91, 0xf6],
};
pub(crate) const NV_ENC_PRESET_P5_GUID: Guid = Guid {
    data1: 0x21c6_e6b4,
    data2: 0x297a,
    data3: 0x4cba,
    data4: [0x99, 0x8f, 0xb6, 0xcb, 0xde, 0x72, 0xad, 0xe3],
};
pub(crate) const NV_ENC_PRESET_P6_GUID: Guid = Guid {
    data1: 0x8e75_c279,
    data2: 0x6299,
    data3: 0x4ab6,
    data4: [0x83, 0x02, 0x0b, 0x21, 0x5a, 0x33, 0x5c, 0xf5],
};
pub(crate) const NV_ENC_PRESET_P7_GUID: Guid = Guid {
    data1: 0x8484_8c12,
    data2: 0x6f71,
    data3: 0x4c13,
    data4: [0x93, 0x1b, 0x53, 0xe2, 0x83, 0xf5, 0x79, 0x74],
};

/// `NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS`.
#[repr(C)]
pub(crate) struct NvEncOpenEncodeSessionExParams {
    pub version: u32,
    pub device_type: u32,
    pub device: *mut c_void,
    pub _reserved: *mut c_void,
    pub api_version: u32,
    pub _reserved1: [u32; 253],
    pub _reserved2: [*mut c_void; 64],
}

/// `NV_ENC_CAPS_PARAM`.
#[repr(C)]
pub(crate) struct NvEncCapsParam {
    pub version: u32,
    pub caps_to_query: u32,
    pub _reserved: [u32; 62],
}

/// `NV_ENC_EVENT_PARAMS`.
#[repr(C)]
pub(crate) struct NvEncEventParams {
    pub version: u32,
    pub _reserved: u32,
    pub completion_event: *mut c_void,
    pub _reserved1: [u32; 254],
    pub _reserved2: [*mut c_void; 64],
}

/// `NV_ENC_SEQUENCE_PARAM_PAYLOAD`.
#[repr(C)]
pub(crate) struct NvEncSequenceParamPayload {
    pub version: u32,
    pub in_buffer_size: u32,
    pub sps_id: u32,
    pub pps_id: u32,
    pub spspps_buffer: *mut c_void,
    pub out_spspps_payload_size: *mut u32,
    pub _reserved: [u32; 250],
    pub _reserved2: [*mut c_void; 64],
}

/// The `void* encoder` every session call takes.
pub(crate) type EncoderHandle = *mut c_void;

/// `NvEncodeAPIGetMaxSupportedVersion`, exported by `nvEncodeAPI64.dll`.
pub(crate) type FnGetMaxSupportedVersion = unsafe extern "system" fn(*mut u32) -> NvEncStatus;
/// `NvEncodeAPICreateInstance`, exported by `nvEncodeAPI64.dll`.
pub(crate) type FnCreateInstance =
    unsafe extern "system" fn(*mut NvEncodeApiFunctionList) -> NvEncStatus;

pub(crate) type FnOpenEncodeSessionEx = unsafe extern "system" fn(
    *mut NvEncOpenEncodeSessionExParams,
    *mut EncoderHandle,
) -> NvEncStatus;
pub(crate) type FnGetEncodeGuidCount =
    unsafe extern "system" fn(EncoderHandle, *mut u32) -> NvEncStatus;
pub(crate) type FnGetEncodeGuids =
    unsafe extern "system" fn(EncoderHandle, *mut Guid, u32, *mut u32) -> NvEncStatus;
pub(crate) type FnGetEncodeCaps =
    unsafe extern "system" fn(EncoderHandle, Guid, *mut NvEncCapsParam, *mut i32) -> NvEncStatus;
pub(crate) type FnGetEncodePresetConfigEx = unsafe extern "system" fn(
    EncoderHandle,
    Guid,
    Guid,
    u32,
    *mut NvEncPresetConfig,
) -> NvEncStatus;
pub(crate) type FnInitializeEncoder =
    unsafe extern "system" fn(EncoderHandle, *mut NvEncInitializeParams) -> NvEncStatus;
pub(crate) type FnReconfigureEncoder =
    unsafe extern "system" fn(EncoderHandle, *mut NvEncReconfigureParams) -> NvEncStatus;
pub(crate) type FnCreateBitstreamBuffer =
    unsafe extern "system" fn(EncoderHandle, *mut NvEncCreateBitstreamBuffer) -> NvEncStatus;
pub(crate) type FnEncodePicture =
    unsafe extern "system" fn(EncoderHandle, *mut NvEncPicParams) -> NvEncStatus;
pub(crate) type FnLockBitstream =
    unsafe extern "system" fn(EncoderHandle, *mut NvEncLockBitstream) -> NvEncStatus;
pub(crate) type FnGetSequenceParams =
    unsafe extern "system" fn(EncoderHandle, *mut NvEncSequenceParamPayload) -> NvEncStatus;
pub(crate) type FnAsyncEvent =
    unsafe extern "system" fn(EncoderHandle, *mut NvEncEventParams) -> NvEncStatus;
pub(crate) type FnMapInputResource =
    unsafe extern "system" fn(EncoderHandle, *mut NvEncMapInputResource) -> NvEncStatus;
pub(crate) type FnRegisterResource =
    unsafe extern "system" fn(EncoderHandle, *mut NvEncRegisterResource) -> NvEncStatus;
/// The calls that take one opaque NVENC pointer: destroy and unlock a bitstream buffer, unmap
/// an input, unregister a resource.
pub(crate) type FnWithPointer =
    unsafe extern "system" fn(EncoderHandle, *mut c_void) -> NvEncStatus;
pub(crate) type FnDestroyEncoder = unsafe extern "system" fn(EncoderHandle) -> NvEncStatus;
pub(crate) type FnGetLastErrorString = unsafe extern "system" fn(EncoderHandle) -> *const c_char;

/// `NV_ENCODE_API_FUNCTION_LIST`: the entries bsp-encode calls are typed, the others are opaque
/// pointers of the same size.
#[repr(C)]
pub(crate) struct NvEncodeApiFunctionList {
    pub version: u32,
    pub _reserved: u32,
    pub _nv_enc_open_encode_session: *mut c_void,
    pub nv_enc_get_encode_guid_count: Option<FnGetEncodeGuidCount>,
    pub _nv_enc_get_encode_profile_guid_count: *mut c_void,
    pub _nv_enc_get_encode_profile_guids: *mut c_void,
    pub nv_enc_get_encode_guids: Option<FnGetEncodeGuids>,
    pub _nv_enc_get_input_format_count: *mut c_void,
    pub _nv_enc_get_input_formats: *mut c_void,
    pub nv_enc_get_encode_caps: Option<FnGetEncodeCaps>,
    pub _nv_enc_get_encode_preset_count: *mut c_void,
    pub _nv_enc_get_encode_preset_guids: *mut c_void,
    pub _nv_enc_get_encode_preset_config: *mut c_void,
    pub nv_enc_initialize_encoder: Option<FnInitializeEncoder>,
    pub _nv_enc_create_input_buffer: *mut c_void,
    pub _nv_enc_destroy_input_buffer: *mut c_void,
    pub nv_enc_create_bitstream_buffer: Option<FnCreateBitstreamBuffer>,
    pub nv_enc_destroy_bitstream_buffer: Option<FnWithPointer>,
    pub nv_enc_encode_picture: Option<FnEncodePicture>,
    pub nv_enc_lock_bitstream: Option<FnLockBitstream>,
    pub nv_enc_unlock_bitstream: Option<FnWithPointer>,
    pub _nv_enc_lock_input_buffer: *mut c_void,
    pub _nv_enc_unlock_input_buffer: *mut c_void,
    pub _nv_enc_get_encode_stats: *mut c_void,
    pub nv_enc_get_sequence_params: Option<FnGetSequenceParams>,
    pub nv_enc_register_async_event: Option<FnAsyncEvent>,
    pub nv_enc_unregister_async_event: Option<FnAsyncEvent>,
    pub nv_enc_map_input_resource: Option<FnMapInputResource>,
    pub nv_enc_unmap_input_resource: Option<FnWithPointer>,
    pub nv_enc_destroy_encoder: Option<FnDestroyEncoder>,
    pub _nv_enc_invalidate_ref_frames: *mut c_void,
    pub nv_enc_open_encode_session_ex: Option<FnOpenEncodeSessionEx>,
    pub nv_enc_register_resource: Option<FnRegisterResource>,
    pub nv_enc_unregister_resource: Option<FnWithPointer>,
    pub nv_enc_reconfigure_encoder: Option<FnReconfigureEncoder>,
    pub _reserved1: *mut c_void,
    pub _nv_enc_create_mv_buffer: *mut c_void,
    pub _nv_enc_destroy_mv_buffer: *mut c_void,
    pub _nv_enc_run_motion_estimation_only: *mut c_void,
    pub nv_enc_get_last_error_string: Option<FnGetLastErrorString>,
    pub _nv_enc_set_io_cuda_streams: *mut c_void,
    pub nv_enc_get_encode_preset_config_ex: Option<FnGetEncodePresetConfigEx>,
    pub _nv_enc_get_sequence_param_ex: *mut c_void,
    pub _nv_enc_restore_encoder_state: *mut c_void,
    pub _nv_enc_lookahead_picture: *mut c_void,
    pub _reserved2: [*mut c_void; 275],
}

/// An FFI struct whose all-zero bit pattern is a valid value: integers, raw pointers,
/// `Option<fn>` and unions of those. NVENC asks for every reserved field to be zero, so each
/// struct starts zeroed and the code sets only what it means.
///
/// # Safety
/// Implement only for `#[repr(C)]` types whose every field accepts all-zero bytes.
pub(crate) unsafe trait Zeroable: Sized {
    fn zeroed() -> Self {
        // SAFETY: the implementor guarantees that all-zero bytes are a valid `Self`.
        unsafe { std::mem::zeroed() }
    }
}

// SAFETY: integers, raw pointers and `Option<fn>` only.
unsafe impl Zeroable for NvEncOpenEncodeSessionExParams {}
// SAFETY: integers only.
unsafe impl Zeroable for NvEncCapsParam {}
// SAFETY: integers and raw pointers only.
unsafe impl Zeroable for NvEncEventParams {}
// SAFETY: integers and raw pointers only.
unsafe impl Zeroable for NvEncSequenceParamPayload {}
// SAFETY: integers, raw pointers and `Option<fn>` only (`None` is the null pointer).
unsafe impl Zeroable for NvEncodeApiFunctionList {}
