//! What the decoder calls of AMF's C interface beyond bsp-sdk's declarations: the decoder
//! components and their properties (`components/VideoDecoderUVD.h`), and views of the vtables
//! with the slots a decoder needs (an input buffer, `Flush`, the output caps, a surface's planes
//! and pts). Transcribed by hand from the headers bsp-sdk vendors (`crates/bsp-sdk/vendor/amf`,
//! AMF v1.5.3) and checked against what a C compiler makes of them (`layout_tests`, fixture
//! `tests/amf/amf_decoder_layout.txt`).
//!
//! - **Views.** Each vtable here is declared whole: the called slots at the header's offsets,
//!   every other slot padding of pointer size, so the struct has the header's size. bsp-sdk's own
//!   vtables lack these slots and keep their objects' pointers private, so the decoder holds its
//!   own (`super::objects`); the loader, the variants, the factory and the result names stay
//!   bsp-sdk's.
//! - **Reference counts** as bsp-sdk's `amf_sys` says: an object from an out pointer carries one
//!   reference; a plane belongs to its surface.

use std::ffi::c_void;

use bsp_sdk::amf::amf_sys::{AmfGuid, AmfResult, AmfVariant};
use windows::core::{PCWSTR, w};

/// `AMF_RESULT` values the decoder tells apart, beyond bsp-sdk's.
pub const AMF_NOT_FOUND: AmfResult = 11;
pub const AMF_RESOLUTION_CHANGED: AmfResult = 26;
pub const AMF_INVALID_RESOLUTION: AmfResult = 29;
pub const AMF_SURFACE_FORMAT_NOT_SUPPORTED: AmfResult = 31;
pub const AMF_DECODER_NOT_PRESENT: AmfResult = 33;
pub const AMF_DECODER_NO_FREE_SURFACES: AmfResult = 35;

/// `AMF_ACCELERATION_TYPE`: the decoder runs on the GPU's video engine.
pub const AMF_ACCEL_HARDWARE: i32 = 0;

/// `AMF_SURFACE_FORMAT` values: the 4:4:4 outputs a 4:4:4 stream would need.
pub const AMF_SURFACE_AYUV: i32 = 15;
pub const AMF_SURFACE_Y410: i32 = 16;

/// `IID_AMFSurface()`.
pub const IID_AMF_SURFACE: AmfGuid = AmfGuid {
    data1: 0x3075_dbe3,
    data2: 0x8718,
    data3: 0x4cfa,
    data4: [0x86, 0xfb, 0x21, 0x14, 0xc0, 0xa5, 0xa4, 0x51],
};

// The decoder components (`VideoDecoderUVD.h`).
pub const AMF_VIDEO_DECODER_UVD_H264_AVC: PCWSTR = w!("AMFVideoDecoderUVD_H264_AVC");
pub const AMF_VIDEO_DECODER_HW_H265_HEVC: PCWSTR = w!("AMFVideoDecoderHW_H265_HEVC");
pub const AMF_VIDEO_DECODER_HW_AV1: PCWSTR = w!("AMFVideoDecoderHW_AV1");

// Its properties, set before `Init`.
pub const AMF_TIMESTAMP_MODE: PCWSTR = w!("TimestampMode");
pub const AMF_VIDEO_DECODER_REORDER_MODE: PCWSTR = w!("ReorderMode");
pub const AMF_VIDEO_DECODER_SURFACE_CPU: PCWSTR = w!("SurfaceCpu");

/// `AMF_VIDEO_DECODER_MODE_ENUM`.
pub const AMF_VIDEO_DECODER_MODE_REGULAR: i64 = 0;
pub const AMF_VIDEO_DECODER_MODE_LOW_LATENCY: i64 = 2;
/// `AMF_TIMESTAMP_MODE_ENUM`: each frame keeps its own sample's pts, unsorted.
pub const AMF_TS_DECODE: i64 = 2;

type Pad = usize;

/// `AMFContext`, as the decoder sees it.
#[repr(C)]
pub struct Context {
    pub vtbl: *const ContextVtbl,
}

#[repr(C)]
pub struct ContextVtbl {
    _acquire: Pad,
    pub release: unsafe extern "system" fn(*mut Context) -> i32,
    _query_interface_and_storage: [Pad; 11],
    pub terminate: unsafe extern "system" fn(*mut Context) -> AmfResult,
    _dx9: [Pad; 4],
    pub init_dx11: unsafe extern "system" fn(*mut Context, *mut c_void, i32) -> AmfResult,
    _dx11_opencl_opengl_xv_gralloc: [Pad; 24],
    pub alloc_buffer:
        unsafe extern "system" fn(*mut Context, i32, usize, *mut *mut Buffer) -> AmfResult,
    _surfaces_and_compute: [Pad; 11],
}

/// `AMFComponent`, as the decoder sees it.
#[repr(C)]
pub struct Component {
    pub vtbl: *const ComponentVtbl,
}

#[repr(C)]
pub struct ComponentVtbl {
    _acquire: Pad,
    pub release: unsafe extern "system" fn(*mut Component) -> i32,
    _query_interface: Pad,
    pub set_property:
        unsafe extern "system" fn(*mut Component, *const u16, AmfVariant) -> AmfResult,
    _get_property_storage_and_property_info: [Pad; 13],
    pub init: unsafe extern "system" fn(*mut Component, i32, i32, i32) -> AmfResult,
    _re_init: Pad,
    pub terminate: unsafe extern "system" fn(*mut Component) -> AmfResult,
    pub drain: unsafe extern "system" fn(*mut Component) -> AmfResult,
    pub flush: unsafe extern "system" fn(*mut Component) -> AmfResult,
    pub submit_input: unsafe extern "system" fn(*mut Component, *mut Data) -> AmfResult,
    pub query_output: unsafe extern "system" fn(*mut Component, *mut *mut Data) -> AmfResult,
    _context_and_allocator: [Pad; 2],
    pub get_caps: unsafe extern "system" fn(*mut Component, *mut *mut Caps) -> AmfResult,
    _optimize: Pad,
}

/// `AMFCaps`.
#[repr(C)]
pub struct Caps {
    pub vtbl: *const CapsVtbl,
}

#[repr(C)]
pub struct CapsVtbl {
    _acquire: Pad,
    pub release: unsafe extern "system" fn(*mut Caps) -> i32,
    _query_interface_and_storage: [Pad; 11],
    pub get_acceleration_type: unsafe extern "system" fn(*mut Caps) -> i32,
    pub get_input_caps: unsafe extern "system" fn(*mut Caps, *mut *mut IoCaps) -> AmfResult,
    pub get_output_caps: unsafe extern "system" fn(*mut Caps, *mut *mut IoCaps) -> AmfResult,
}

/// `AMFIOCaps`.
#[repr(C)]
pub struct IoCaps {
    pub vtbl: *const IoCapsVtbl,
}

#[repr(C)]
pub struct IoCapsVtbl {
    _acquire: Pad,
    pub release: unsafe extern "system" fn(*mut IoCaps) -> i32,
    _query_interface: Pad,
    pub get_width_range: unsafe extern "system" fn(*mut IoCaps, *mut i32, *mut i32),
    pub get_height_range: unsafe extern "system" fn(*mut IoCaps, *mut i32, *mut i32),
    _vert_align: Pad,
    pub get_num_of_formats: unsafe extern "system" fn(*mut IoCaps) -> i32,
    pub get_format_at: unsafe extern "system" fn(*mut IoCaps, i32, *mut i32, *mut u8) -> AmfResult,
    _memory_types_interlaced: [Pad; 3],
}

/// `AMFData`: what `QueryOutput` hands out and `SubmitInput` takes.
#[repr(C)]
pub struct Data {
    pub vtbl: *const DataVtbl,
}

#[repr(C)]
pub struct DataVtbl {
    _acquire: Pad,
    pub release: unsafe extern "system" fn(*mut Data) -> i32,
    pub query_interface:
        unsafe extern "system" fn(*mut Data, *const AmfGuid, *mut *mut c_void) -> AmfResult,
    _storage_memory_convert_type_pts_duration: [Pad; 20],
}

/// `AMFBuffer`: one sample's bytes in host memory.
#[repr(C)]
pub struct Buffer {
    pub vtbl: *const BufferVtbl,
}

#[repr(C)]
pub struct BufferVtbl {
    _acquire: Pad,
    pub release: unsafe extern "system" fn(*mut Buffer) -> i32,
    _query_interface_storage_data: [Pad; 17],
    pub set_pts: unsafe extern "system" fn(*mut Buffer, i64),
    _pts_duration_set_size: [Pad; 4],
    pub get_size: unsafe extern "system" fn(*mut Buffer) -> usize,
    pub get_native: unsafe extern "system" fn(*mut Buffer) -> *mut c_void,
    _observers: [Pad; 2],
}

/// `AMFSurface`: one decoded picture.
#[repr(C)]
pub struct Surface {
    pub vtbl: *const SurfaceVtbl,
}

#[repr(C)]
pub struct SurfaceVtbl {
    _acquire: Pad,
    pub release: unsafe extern "system" fn(*mut Surface) -> i32,
    _query_interface_and_storage: [Pad; 11],
    pub get_memory_type: unsafe extern "system" fn(*mut Surface) -> i32,
    _duplicate: Pad,
    pub convert: unsafe extern "system" fn(*mut Surface, i32) -> AmfResult,
    _interop_type_reusable_set_pts: [Pad; 4],
    pub get_pts: unsafe extern "system" fn(*mut Surface) -> i64,
    _duration: [Pad; 2],
    pub get_format: unsafe extern "system" fn(*mut Surface) -> i32,
    pub get_planes_count: unsafe extern "system" fn(*mut Surface) -> usize,
    pub get_plane_at: unsafe extern "system" fn(*mut Surface, usize) -> *mut Plane,
    _plane_frame_type_crop_copy_observers: [Pad; 7],
}

/// `AMFPlane`, owned by its surface.
#[repr(C)]
pub struct Plane {
    pub vtbl: *const PlaneVtbl,
}

#[repr(C)]
pub struct PlaneVtbl {
    _interface_and_type: [Pad; 4],
    pub get_native: unsafe extern "system" fn(*mut Plane) -> *mut c_void,
    pub get_pixel_size_in_bytes: unsafe extern "system" fn(*mut Plane) -> i32,
    pub get_offset_x: unsafe extern "system" fn(*mut Plane) -> i32,
    pub get_offset_y: unsafe extern "system" fn(*mut Plane) -> i32,
    pub get_width: unsafe extern "system" fn(*mut Plane) -> i32,
    pub get_height: unsafe extern "system" fn(*mut Plane) -> i32,
    pub get_h_pitch: unsafe extern "system" fn(*mut Plane) -> i32,
    _v_pitch_tiled: [Pad; 2],
}
