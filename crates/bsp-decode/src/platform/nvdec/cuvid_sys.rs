//! The NVDEC items the player calls, transcribed from `vendor/nvdec/dynlink_cuviddec.h` and
//! `dynlink_nvcuvid.h` (nv-codec-headers `n13.1.15.0`, NVDEC API 13.1).
//!
//! Transcription rules (rule `rust`, RS-AGENT-05; the same as bsp-encode's `nvenc_sys`):
//! - Only the items the player calls are declared; every struct is complete, so its size and the
//!   offsets of its fields match the header.
//! - A C enum is a `u32` plus the header's constants for the values used (MSVC enums are 32-bit
//!   `int`; every value used is non-negative). `tcu_ulong` is `unsigned long`, 32 bits on Windows.
//! - A run of bit fields is the `u32` word it occupies.
//! - A union is the member we touch, or opaque bytes of the header's size when we never touch it.
//!   `CUVIDPICPARAMS` only passes from the parser's callback to `cuvidDecodePicture`, so it is
//!   opaque bytes of its exact size and alignment.
//! - A field Rust never reads or writes carries a leading underscore and stays at the zero the
//!   header asks reserved fields to be.
//!
//! `layout_tests` compares every size, alignment, offset and constant declared here with the C
//! compiler's view of the headers (`tests/fixtures/nvdec_layout.txt`, made by
//! `vendor/nvdec/layout_probe.c`).

use std::ffi::c_void;

use super::cuda_sys::{CuDevicePtr, CuResult, CuStream};

/// `CUvideodecoder`, `CUvideoparser`, `CUvideoctxlock`: opaque handles.
pub(crate) type CuVideoDecoder = *mut c_void;
pub(crate) type CuVideoParser = *mut c_void;
pub(crate) type CuVideoCtxLock = *mut c_void;

/// `cudaVideoCodec_H264`.
pub(crate) const CUDA_VIDEO_CODEC_H264: u32 = 4;
/// `cudaVideoCodec_HEVC`.
pub(crate) const CUDA_VIDEO_CODEC_HEVC: u32 = 8;
/// `cudaVideoCodec_AV1`.
pub(crate) const CUDA_VIDEO_CODEC_AV1: u32 = 11;
/// `cudaVideoChromaFormat_420`.
pub(crate) const CUDA_VIDEO_CHROMA_FORMAT_420: u32 = 1;
/// `cudaVideoChromaFormat_444`.
pub(crate) const CUDA_VIDEO_CHROMA_FORMAT_444: u32 = 3;
/// `cudaVideoSurfaceFormat_NV12` and `_P016` (16-bit samples, the value in the high bits).
pub(crate) const CUDA_VIDEO_SURFACE_FORMAT_NV12: u32 = 0;
pub(crate) const CUDA_VIDEO_SURFACE_FORMAT_P016: u32 = 1;
/// `cudaVideoSurfaceFormat_YUV444` and `_YUV444_16Bit`: three planes of the frame's size, the
/// luma rows, then the U rows, then the V rows (16-bit samples with the value in the high bits).
pub(crate) const CUDA_VIDEO_SURFACE_FORMAT_YUV444: u32 = 2;
pub(crate) const CUDA_VIDEO_SURFACE_FORMAT_YUV444_16BIT: u32 = 3;
/// `cudaVideoDeinterlaceMode_Weave`: progressive content, no deinterlacing.
pub(crate) const CUDA_VIDEO_DEINTERLACE_MODE_WEAVE: u32 = 0;
/// `cudaVideoCreate_PreferCUVID`: the dedicated video engines, no context lock needed.
pub(crate) const CUDA_VIDEO_CREATE_PREFER_CUVID: u32 = 4;
/// `CUvideopacketflags`.
pub(crate) const CUVID_PKT_TIMESTAMP: u32 = 0x02;
pub(crate) const CUVID_PKT_ENDOFPICTURE: u32 = 0x08;

/// `CUVIDDECODECAPS`.
#[repr(C)]
pub(crate) struct CuvidDecodeCaps {
    pub codec_type: u32,
    pub chroma_format: u32,
    pub bit_depth_minus8: u32,
    pub _reserved1: [u32; 3],
    pub is_supported: u8,
    pub _num_nvdecs: u8,
    pub output_format_mask: u16,
    pub max_width: u32,
    pub max_height: u32,
    pub max_mb_count: u32,
    pub min_width: u16,
    pub min_height: u16,
    pub _is_histogram_supported: u8,
    pub _counter_bit_depth: u8,
    pub _max_histogram_bins: u16,
    pub _is_decode_stats_supported: u8,
    pub _reserved4: [u8; 3],
    pub _reserved3: [u32; 9],
}

/// The `{ short left, top, right, bottom; }` rectangles of `CUVIDDECODECREATEINFO`.
#[repr(C)]
pub(crate) struct ShortRect {
    pub left: i16,
    pub top: i16,
    pub right: i16,
    pub bottom: i16,
}

/// `CUVIDDECODECREATEINFO`.
#[repr(C)]
pub(crate) struct CuvidDecodeCreateInfo {
    pub width: u32,
    pub height: u32,
    pub num_decode_surfaces: u32,
    pub codec_type: u32,
    pub chroma_format: u32,
    pub creation_flags: u32,
    pub bit_depth_minus8: u32,
    pub _intra_decode_only: u32,
    pub max_width: u32,
    pub max_height: u32,
    pub _reserved1: u32,
    pub display_area: ShortRect,
    pub output_format: u32,
    pub deinterlace_mode: u32,
    pub target_width: u32,
    pub target_height: u32,
    pub num_output_surfaces: u32,
    pub _vid_lock: CuVideoCtxLock,
    pub _target_rect: ShortRect,
    pub _enable_histogram: u32,
    pub _enable_decode_features: u32,
    pub _reserved2: [u32; 3],
}

/// `CUVIDPICPARAMS`: opaque (module doc), handed from the parser to the decoder.
#[repr(C, align(8))]
pub(crate) struct CuvidPicParams {
    _opaque: [u8; CUVID_PIC_PARAMS_SIZE],
}

/// `sizeof(CUVIDPICPARAMS)` on x64 (the layout test checks it).
pub(crate) const CUVID_PIC_PARAMS_SIZE: usize = 4280;

/// `CUVIDPROCPARAMS`.
#[repr(C)]
pub(crate) struct CuvidProcParams {
    pub progressive_frame: i32,
    pub _second_field: i32,
    pub _top_field_first: i32,
    pub _unpaired_field: i32,
    pub _reserved_flags: u32,
    pub _reserved_zero: u32,
    pub _raw_input_dptr: u64,
    pub _raw_input_pitch: u32,
    pub _raw_input_format: u32,
    pub _raw_output_dptr: u64,
    pub _raw_output_pitch: u32,
    pub _reserved1: u32,
    pub output_stream: CuStream,
    pub _reserved: [u32; 46],
    pub _histogram_dptr: *mut u64,
    pub _cuvid_proc_ext: *mut c_void,
}

/// The `{ int left, top, right, bottom; }` display area of `CUVIDEOFORMAT`.
#[repr(C)]
pub(crate) struct IntRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// `CUVIDEOFORMAT`.
#[repr(C)]
pub(crate) struct CuVideoFormat {
    pub codec: u32,
    pub _frame_rate: [u32; 2],
    pub progressive_sequence: u8,
    pub bit_depth_luma_minus8: u8,
    pub bit_depth_chroma_minus8: u8,
    pub min_num_decode_surfaces: u8,
    pub coded_width: u32,
    pub coded_height: u32,
    pub display_area: IntRect,
    pub chroma_format: u32,
    pub _bitrate: u32,
    pub _display_aspect_ratio: [i32; 2],
    /// `video_format : 3`, `video_full_range_flag : 1`, `reserved_zero_bits : 4`, then
    /// `color_primaries`, `transfer_characteristics`, `matrix_coefficients`.
    pub _video_signal_description: [u8; 4],
    pub seqhdr_data_length: u32,
}

/// `CUVIDEOFORMATEX`: the format and the raw sequence header from the system layer.
#[repr(C)]
pub(crate) struct CuVideoFormatEx {
    pub format: CuVideoFormat,
    pub raw_seqhdr_data: [u8; RAW_SEQHDR_CAPACITY],
}

/// The bytes `CUVIDEOFORMATEX::raw_seqhdr_data` holds.
pub(crate) const RAW_SEQHDR_CAPACITY: usize = 1024;

/// `CUVIDSOURCEDATAPACKET`.
#[repr(C)]
pub(crate) struct CuvidSourceDataPacket {
    pub flags: u32,
    pub payload_size: u32,
    pub payload: *const u8,
    pub timestamp: i64,
}

/// `CUVIDPARSERDISPINFO`.
#[repr(C)]
pub(crate) struct CuvidParserDispInfo {
    pub picture_index: i32,
    pub _progressive_frame: i32,
    pub _top_field_first: i32,
    pub _repeat_first_field: i32,
    pub timestamp: i64,
}

/// `PFNVIDSEQUENCECALLBACK`, `PFNVIDDECODECALLBACK`, `PFNVIDDISPLAYCALLBACK`.
pub(crate) type SequenceCallback =
    Option<unsafe extern "system" fn(*mut c_void, *mut CuVideoFormat) -> i32>;
pub(crate) type DecodeCallback =
    Option<unsafe extern "system" fn(*mut c_void, *mut CuvidPicParams) -> i32>;
pub(crate) type DisplayCallback =
    Option<unsafe extern "system" fn(*mut c_void, *mut CuvidParserDispInfo) -> i32>;

/// `CUVIDPARSERPARAMS`.
#[repr(C)]
pub(crate) struct CuvidParserParams {
    pub codec_type: u32,
    pub max_num_decode_surfaces: u32,
    pub clock_rate: u32,
    pub error_threshold: u32,
    pub max_display_delay: u32,
    /// `bAnnexb : 1`, `bMemoryOptimize : 1`, `uReserved : 30`; all zero (low-overhead OBUs).
    pub _flags: u32,
    pub _reserved1: [u32; 4],
    pub user_data: *mut c_void,
    pub sequence_callback: SequenceCallback,
    pub decode_picture: DecodeCallback,
    pub display_picture: DisplayCallback,
    /// `pfnGetOperatingPoint`: unset, so the parser picks operating point 0 \[docs\].
    pub _get_operating_point: *mut c_void,
    pub _get_sei_msg: *mut c_void,
    pub _reserved2: [*mut c_void; 5],
    pub ext_video_info: *mut CuVideoFormatEx,
}

pub(crate) type FnGetDecoderCaps = unsafe extern "system" fn(*mut CuvidDecodeCaps) -> CuResult;
pub(crate) type FnCreateDecoder =
    unsafe extern "system" fn(*mut CuVideoDecoder, *mut CuvidDecodeCreateInfo) -> CuResult;
pub(crate) type FnDestroyDecoder = unsafe extern "system" fn(CuVideoDecoder) -> CuResult;
pub(crate) type FnDecodePicture =
    unsafe extern "system" fn(CuVideoDecoder, *mut CuvidPicParams) -> CuResult;
pub(crate) type FnMapVideoFrame64 = unsafe extern "system" fn(
    CuVideoDecoder,
    picture_index: i32,
    *mut CuDevicePtr,
    pitch: *mut u32,
    *mut CuvidProcParams,
) -> CuResult;
pub(crate) type FnUnmapVideoFrame64 =
    unsafe extern "system" fn(CuVideoDecoder, CuDevicePtr) -> CuResult;
pub(crate) type FnCreateVideoParser =
    unsafe extern "system" fn(*mut CuVideoParser, *mut CuvidParserParams) -> CuResult;
pub(crate) type FnParseVideoData =
    unsafe extern "system" fn(CuVideoParser, *mut CuvidSourceDataPacket) -> CuResult;
pub(crate) type FnDestroyVideoParser = unsafe extern "system" fn(CuVideoParser) -> CuResult;

/// An FFI struct whose all-zero bit pattern is a valid value: integers, raw pointers, `Option<fn>`
/// and arrays of those. The headers ask every reserved field to be zero, so each struct starts
/// zeroed and the code sets only what it means (bsp-encode's `Zeroable`).
///
/// # Safety
/// Implement only for `#[repr(C)]` types whose every field accepts all-zero bytes.
pub(crate) unsafe trait Zeroable: Sized {
    fn zeroed() -> Self {
        // SAFETY: the implementor guarantees that all-zero bytes are a valid `Self`.
        unsafe { std::mem::zeroed() }
    }
}

// SAFETY: integers only.
unsafe impl Zeroable for CuvidDecodeCaps {}
// SAFETY: integers and a raw pointer only.
unsafe impl Zeroable for CuvidDecodeCreateInfo {}
// SAFETY: integers and raw pointers only.
unsafe impl Zeroable for CuvidProcParams {}
// SAFETY: integers and byte arrays only.
unsafe impl Zeroable for CuVideoFormatEx {}
// SAFETY: integers, raw pointers and `Option<fn>` only (`None` is the null pointer).
unsafe impl Zeroable for CuvidParserParams {}
