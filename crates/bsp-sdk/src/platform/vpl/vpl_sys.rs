//! Hand-written declarations of the parts of the oneVPL API 2.17 the oneVPL encoder and decoder use,
//! transcribed from the vendored headers (`vendor/vpl/include/vpl/`: `mfxdefs.h`, `mfxcommon.h`,
//! `mfxstructures.h`, `mfxsession.h`, `mfxvideo.h`). Only what is used is declared; a field the
//! backend never touches is folded into a reserved array of the same size, so the offsets of the
//! fields it does touch are the header's (`super::layout_tests`).
//!
//! The headers pack their structures: `MFX_PACK_BEGIN_USUAL_STRUCT` is `pack(4)`,
//! `MFX_PACK_BEGIN_STRUCT_W_PTR` and `..._W_L_TYPE` are `pack(8)` on x64. Every structure here
//! has only fields whose natural alignment the pack does not lower, so `repr(C)` gives the
//! header's layout; the layout test proves it for each one.
//!
//! The header's names are kept in the doc comments; Rust names are snake case.

use std::ffi::c_void;

/// `mfxStatus`.
pub type Status = i32;
/// `mfxSession`, an opaque handle of the runtime.
pub type Session = *mut c_void;
/// `mfxSyncPoint`, an opaque handle of the runtime.
pub type SyncPoint = *mut c_void;
/// `mfxHDL` and `mfxMemId`.
pub type Hdl = *mut c_void;
/// `mfxIMPL`: the implementation a session runs on.
pub type Impl = i32;

/// The status codes the backend names (`mfxStatus`); `super::status` holds all of them.
pub const MFX_ERR_NONE: Status = 0;
pub const MFX_ERR_UNSUPPORTED: Status = -3;
pub const MFX_ERR_MORE_DATA: Status = -10;
pub const MFX_ERR_MORE_SURFACE: Status = -11;
pub const MFX_ERR_INVALID_VIDEO_PARAM: Status = -15;
pub const MFX_WRN_IN_EXECUTION: Status = 1;
pub const MFX_WRN_DEVICE_BUSY: Status = 2;
pub const MFX_WRN_VIDEO_PARAM_CHANGED: Status = 3;
pub const MFX_WRN_PARTIAL_ACCELERATION: Status = 4;

/// The base implementation types of `mfxIMPL` (`MFX_IMPL_BASETYPE` keeps the low byte).
pub const MFX_IMPL_SOFTWARE: Impl = 0x0001;
pub const MFX_IMPL_HARDWARE: Impl = 0x0002;
pub const MFX_IMPL_HARDWARE_ANY: Impl = 0x0004;
pub const MFX_IMPL_HARDWARE2: Impl = 0x0005;
pub const MFX_IMPL_HARDWARE3: Impl = 0x0006;
pub const MFX_IMPL_HARDWARE4: Impl = 0x0007;

/// `MFX_IMPL_BASETYPE`: the implementation type without the acceleration flags.
pub const fn impl_base_type(implementation: Impl) -> Impl {
    implementation & 0x00ff
}

/// `mfxAccelerationMode::MFX_ACCEL_MODE_VIA_D3D11`.
pub const MFX_ACCEL_MODE_VIA_D3D11: u32 = 0x0300;
/// `mfxHandleType::MFX_HANDLE_D3D11_DEVICE`.
pub const MFX_HANDLE_D3D11_DEVICE: u32 = 3;

/// `MFX_MAKEFOURCC`: the four characters, the first in the lowest byte.
const fn fourcc(code: [u8; 4]) -> u32 {
    u32::from_le_bytes(code)
}

pub const MFX_FOURCC_NV12: u32 = fourcc(*b"NV12");
pub const MFX_FOURCC_P010: u32 = fourcc(*b"P010");
pub const MFX_FOURCC_AYUV: u32 = fourcc(*b"AYUV");
pub const MFX_FOURCC_Y410: u32 = fourcc(*b"Y410");
pub const MFX_CODEC_AVC: u32 = fourcc(*b"AVC ");
pub const MFX_CODEC_HEVC: u32 = fourcc(*b"HEVC");
pub const MFX_CODEC_AV1: u32 = fourcc(*b"AV1 ");

pub const MFX_EXTBUFF_CODING_OPTION: u32 = fourcc(*b"CDOP");
pub const MFX_EXTBUFF_CODING_OPTION_SPSPPS: u32 = fourcc(*b"COSP");
pub const MFX_EXTBUFF_CODING_OPTION_VPS: u32 = fourcc(*b"COVP");
pub const MFX_EXTBUFF_VIDEO_SIGNAL_INFO: u32 = fourcc(*b"VSIN");
pub const MFX_EXTBUFF_ENCODER_RESET_OPTION: u32 = fourcc(*b"ENRO");
pub const MFX_EXTBUFF_ENCODER_ROI: u32 = fourcc(*b"EROI");
pub const MFX_EXTBUFF_AV1_BITSTREAM_PARAM: u32 = fourcc(*b"A1BS");

pub const MFX_PROFILE_AVC_HIGH: u16 = 100;
pub const MFX_PROFILE_HEVC_MAIN: u16 = 1;
pub const MFX_PROFILE_HEVC_MAIN10: u16 = 2;
pub const MFX_PROFILE_AV1_MAIN: u16 = 1;
/// The high-tier bit of an HEVC `CodecLevel`.
pub const MFX_TIER_HEVC_HIGH: u16 = 0x100;
pub const MFX_TARGETUSAGE_BALANCED: u16 = 4;
pub const MFX_RATECONTROL_CBR: u16 = 1;
pub const MFX_RATECONTROL_CQP: u16 = 3;
pub const MFX_GOP_CLOSED: u16 = 1;
pub const MFX_GOP_STRICT: u16 = 2;
pub const MFX_CODINGOPTION_ON: u16 = 0x10;
pub const MFX_CODINGOPTION_OFF: u16 = 0x20;
pub const MFX_IOPATTERN_IN_VIDEO_MEMORY: u16 = 0x01;
pub const MFX_IOPATTERN_OUT_SYSTEM_MEMORY: u16 = 0x20;
pub const MFX_PICSTRUCT_PROGRESSIVE: u16 = 0x01;
pub const MFX_CHROMAFORMAT_YUV420: u16 = 1;
pub const MFX_CHROMAFORMAT_YUV444: u16 = 3;
/// `mfxBitstreamDataFlag::MFX_BITSTREAM_COMPLETE_FRAME`: the bitstream holds whole frames.
pub const MFX_BITSTREAM_COMPLETE_FRAME: u16 = 0x0001;
/// `mfxMemoryFlags::MFX_MAP_READ`.
pub const MFX_MAP_READ: u32 = 0x1;
pub const MFX_FRAMETYPE_I: u16 = 0x0001;
pub const MFX_FRAMETYPE_REF: u16 = 0x0040;
pub const MFX_FRAMETYPE_IDR: u16 = 0x0080;
pub const MFX_ROI_MODE_QP_DELTA: u16 = 1;

/// The most rectangles `mfxExtEncoderROI` holds.
pub const MAX_ROI: usize = 256;

/// `mfxVersion`: the minor number in the low half.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Version {
    pub minor: u16,
    pub major: u16,
}

/// `mfxExtBuffer`, the header of every extended buffer.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ExtBuffer {
    pub buffer_id: u32,
    pub buffer_sz: u32,
}

impl ExtBuffer {
    /// The header of a buffer of type `T` with the id `buffer_id`.
    pub const fn of<T>(buffer_id: u32) -> Self {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "every extended buffer is a few kilobytes at most"
        )]
        let buffer_sz = size_of::<T>() as u32;
        Self { buffer_id, buffer_sz }
    }
}

/// `mfxInitializationParam`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct InitializationParam {
    pub acceleration_mode: u32,
    pub reserved: [u16; 3],
    pub num_ext_param: u16,
    pub ext_param: *mut *mut ExtBuffer,
    pub vendor_impl_id: u32,
    pub reserved2: [u32; 3],
}

/// `mfxFrameId`.
#[expect(clippy::struct_field_names, reason = "the header's names")]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameId {
    pub temporal_id: u16,
    pub priority_id: u16,
    pub dependency_id: u16,
    pub quality_id: u16,
}

/// `mfxFrameInfo`. The union of the size and crop fields with `BufferSize` is declared as its
/// first member, the one an encoder reads.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameInfo {
    pub reserved: [u32; 4],
    pub channel_id: u16,
    pub bit_depth_luma: u16,
    pub bit_depth_chroma: u16,
    pub shift: u16,
    pub frame_id: FrameId,
    pub fourcc: u32,
    pub width: u16,
    pub height: u16,
    pub crop_x: u16,
    pub crop_y: u16,
    pub crop_w: u16,
    pub crop_h: u16,
    pub frame_rate_ext_n: u32,
    pub frame_rate_ext_d: u32,
    pub reserved3: u16,
    pub aspect_ratio_w: u16,
    pub aspect_ratio_h: u16,
    pub pic_struct: u16,
    pub chroma_format: u16,
    pub reserved2: u16,
}

/// `mfxInfoMFX` with the encoder's member of its union. Three fields of that member are
/// themselves unions named by the rate control method: `InitialDelayInKB` or `QPI`,
/// `TargetKbps` or `QPP`, `MaxKbps` or `QPB`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct InfoMfx {
    pub reserved: [u32; 7],
    pub low_power: u16,
    pub brc_param_multiplier: u16,
    pub frame_info: FrameInfo,
    pub codec_id: u32,
    pub codec_profile: u16,
    pub codec_level: u16,
    pub num_thread: u16,
    pub target_usage: u16,
    pub gop_pic_size: u16,
    pub gop_ref_dist: u16,
    pub gop_opt_flag: u16,
    pub idr_interval: u16,
    pub rate_control_method: u16,
    pub initial_delay_or_qpi: u16,
    pub buffer_size_in_kb: u16,
    pub target_kbps_or_qpp: u16,
    pub max_kbps_or_qpb: u16,
    pub num_slice: u16,
    pub num_ref_frame: u16,
    pub encoded_order: u16,
}

/// `mfxVideoParam`. Its union of `mfxInfoMFX` and the larger `mfxInfoVPP` is the first and the
/// rest of the second (`vpp_tail`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VideoParam {
    pub alloc_id: u32,
    pub reserved: [u32; 2],
    pub reserved3: u16,
    pub async_depth: u16,
    pub mfx: InfoMfx,
    pub vpp_tail: [u32; 8],
    pub protected: u16,
    pub io_pattern: u16,
    pub ext_param: *mut *mut ExtBuffer,
    pub num_ext_param: u16,
    pub reserved2: u16,
}

impl Default for VideoParam {
    fn default() -> Self {
        Self {
            alloc_id: 0,
            reserved: [0; 2],
            reserved3: 0,
            async_depth: 0,
            mfx: InfoMfx::default(),
            vpp_tail: [0; 8],
            protected: 0,
            io_pattern: 0,
            ext_param: std::ptr::null_mut(),
            num_ext_param: 0,
            reserved2: 0,
        }
    }
}

/// `mfxFrameData`. The plane pointers are unions of pointer types; one name each.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FrameData {
    pub ext_param: *mut *mut ExtBuffer,
    pub num_ext_param: u16,
    pub reserved: [u16; 9],
    pub mem_type: u16,
    pub pitch_high: u16,
    pub time_stamp: u64,
    pub frame_order: u32,
    pub locked: u16,
    pub pitch_low: u16,
    pub y: *mut u8,
    pub uv: *mut u8,
    pub v: *mut u8,
    pub a: *mut u8,
    pub mem_id: Hdl,
    pub corrupted: u16,
    pub data_flag: u16,
}

/// `mfxFrameSurface1`. The first member is a union of the surface interface pointer with two
/// reserved words; a surface the runtime allocates (API 2.0) sets the interface.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FrameSurface1 {
    pub frame_interface: *mut FrameSurfaceInterface,
    pub version: u16,
    pub reserved1: [u16; 3],
    pub info: FrameInfo,
    pub data: FrameData,
}

/// A function of `mfxFrameSurfaceInterface` on one surface: `AddRef`, `Release`, `Unmap`.
pub type FnSurface = unsafe extern "C" fn(*mut FrameSurface1) -> Status;
/// `Map` (with the access flags) and `Synchronize` (with the wait in milliseconds).
pub type FnSurfaceWith = unsafe extern "C" fn(*mut FrameSurface1, u32) -> Status;

/// `mfxFrameSurfaceInterface`, the runtime's functions on a surface it allocated. The functions
/// the decoder does not call are untyped handles of the same size.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FrameSurfaceInterface {
    pub context: Hdl,
    pub version: u16,
    pub reserved1: [u16; 3],
    pub add_ref: FnSurface,
    pub release: FnSurface,
    pub get_ref_counter: Hdl,
    pub map: FnSurfaceWith,
    pub unmap: FnSurface,
    pub get_native_handle: Hdl,
    pub get_device_handle: Hdl,
    pub synchronize: FnSurfaceWith,
    pub on_complete: Hdl,
    pub query_interface: Hdl,
    pub reserved2: [Hdl; 2],
}

/// `mfxBitstream`. The leading union holds the encrypted-data and extended-buffer pointers, the
/// count and the codec id (24 bytes in all, as its `reserved[6]` alternative).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Bitstream {
    pub encrypted_data: *mut c_void,
    pub ext_param: *mut *mut ExtBuffer,
    pub num_ext_param: u16,
    pub reserved1: u16,
    pub codec_id: u32,
    pub decode_time_stamp: i64,
    pub time_stamp: u64,
    pub data: *mut u8,
    pub data_offset: u32,
    pub data_length: u32,
    pub max_length: u32,
    pub pic_struct: u16,
    pub frame_type: u16,
    pub data_flag: u16,
    pub reserved2: u16,
}

/// `mfxEncodeCtrl`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct EncodeCtrl {
    pub header: ExtBuffer,
    pub reserved: [u32; 4],
    pub reserved1: u16,
    pub mfx_nal_unit_type: u16,
    pub skip_frame: u16,
    pub qp: u16,
    pub frame_type: u16,
    pub num_ext_param: u16,
    pub num_payload: u16,
    pub reserved2: u16,
    pub ext_param: *mut *mut ExtBuffer,
    pub payload: *mut *mut c_void,
}

/// `mfxHDLPair`: what `GetHDL` answers for a D3D11 texture.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HdlPair {
    pub first: Hdl,
    pub second: Hdl,
}

/// The allocator callbacks. The request, response and frame data the runtime passes are not
/// read by the backend, so they are untyped here.
pub type FnAlloc = unsafe extern "C" fn(Hdl, *mut c_void, *mut c_void) -> Status;
pub type FnLock = unsafe extern "C" fn(Hdl, Hdl, *mut c_void) -> Status;
pub type FnGetHdl = unsafe extern "C" fn(Hdl, Hdl, *mut Hdl) -> Status;
pub type FnFree = unsafe extern "C" fn(Hdl, *mut c_void) -> Status;

/// `mfxFrameAllocator`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FrameAllocator {
    pub reserved: [u32; 4],
    pub pthis: Hdl,
    pub alloc: FnAlloc,
    pub lock: FnLock,
    pub unlock: FnLock,
    pub get_hdl: FnGetHdl,
    pub free: FnFree,
}

/// `mfxExtCodingOption`: the four switches the backend sets by name, the rest in reserved runs
/// of the same size.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ExtCodingOption {
    pub header: ExtBuffer,
    /// `reserved1` to `RecoveryPointSEI` and `ViewOutput`.
    pub before_hrd: [u16; 13],
    pub nal_hrd_conformance: u16,
    /// `SingleSeiNalUnit` to `MaxDecFrameBuffering`.
    pub before_aud: [u16; 10],
    pub au_delimiter: u16,
    pub end_of_stream: u16,
    pub pic_timing_sei: u16,
    pub vui_nal_hrd_parameters: u16,
}

/// `mfxExtCodingOptionSPSPPS`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ExtCodingOptionSpsPps {
    pub header: ExtBuffer,
    pub sps_buffer: *mut u8,
    pub pps_buffer: *mut u8,
    pub sps_buf_size: u16,
    pub pps_buf_size: u16,
    pub sps_id: u16,
    pub pps_id: u16,
}

/// `mfxExtCodingOptionVPS`; the buffer pointer is a union with a 64-bit reserved value.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ExtCodingOptionVps {
    pub header: ExtBuffer,
    pub vps_buffer: *mut u8,
    pub vps_buf_size: u16,
    pub vps_id: u16,
    pub reserved: [u16; 6],
}

/// `mfxExtVideoSignalInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ExtVideoSignalInfo {
    pub header: ExtBuffer,
    pub video_format: u16,
    pub video_full_range: u16,
    pub colour_description_present: u16,
    pub colour_primaries: u16,
    pub transfer_characteristics: u16,
    pub matrix_coefficients: u16,
}

/// `mfxExtEncoderResetOption`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ExtEncoderResetOption {
    pub header: ExtBuffer,
    pub start_new_sequence: u16,
    pub reserved: [u16; 11],
}

/// One rectangle of `mfxExtEncoderROI`; `Priority` and `DeltaQP` share their place.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoiRect {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub delta_qp: i16,
    pub reserved2: [u16; 7],
}

/// `mfxExtEncoderROI`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ExtEncoderRoi {
    pub header: ExtBuffer,
    pub num_roi: u16,
    pub roi_mode: u16,
    pub reserved1: [u16; 10],
    pub roi: [RoiRect; MAX_ROI],
}

impl ExtEncoderRoi {
    /// An empty list in QP-delta mode.
    pub fn qp_delta() -> Self {
        Self {
            header: ExtBuffer::of::<Self>(MFX_EXTBUFF_ENCODER_ROI),
            num_roi: 0,
            roi_mode: MFX_ROI_MODE_QP_DELTA,
            reserved1: [0; 10],
            roi: [RoiRect::default(); MAX_ROI],
        }
    }
}

/// `mfxExtAV1BitstreamParam`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ExtAv1BitstreamParam {
    pub header: ExtBuffer,
    pub write_ivf_headers: u16,
    pub reserved: [u16; 31],
}

/// The runtime's exports (`mfxsession.h`, `mfxvideo.h`), each `MFX_CDECL`: the `C` ABI, the same
/// as `system` on x64.
pub type FnInitialize = unsafe extern "C" fn(InitializationParam, *mut Session) -> Status;
pub type FnClose = unsafe extern "C" fn(Session) -> Status;
pub type FnQueryVersion = unsafe extern "C" fn(Session, *mut Version) -> Status;
pub type FnSetHandle = unsafe extern "C" fn(Session, u32, Hdl) -> Status;
pub type FnSetFrameAllocator = unsafe extern "C" fn(Session, *mut FrameAllocator) -> Status;
pub type FnSyncOperation = unsafe extern "C" fn(Session, SyncPoint, u32) -> Status;
pub type FnQuery = unsafe extern "C" fn(Session, *mut VideoParam, *mut VideoParam) -> Status;
pub type FnVideoParam = unsafe extern "C" fn(Session, *mut VideoParam) -> Status;
pub type FnQueryImpl = unsafe extern "C" fn(Session, *mut Impl) -> Status;
pub type FnDecodeHeader = unsafe extern "C" fn(Session, *mut Bitstream, *mut VideoParam) -> Status;
pub type FnDecodeFrameAsync = unsafe extern "C" fn(
    Session,
    *mut Bitstream,
    *mut FrameSurface1,
    *mut *mut FrameSurface1,
    *mut SyncPoint,
) -> Status;
pub type FnEncodeFrameAsync = unsafe extern "C" fn(
    Session,
    *mut EncodeCtrl,
    *mut FrameSurface1,
    *mut Bitstream,
    *mut SyncPoint,
) -> Status;
