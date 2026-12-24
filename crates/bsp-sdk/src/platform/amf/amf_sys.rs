//! The FFI declarations bsp-encode uses of AMF's C interface, transcribed by hand from the vendored
//! headers (`vendor/amf/include`, AMF v1.5.3). Only what the backend calls is declared;
//! the layout test checks every size, field offset, vtable slot offset and constant here against
//! what a C compiler makes of the headers (`layout_tests`, fixture `tests/fixtures/amf_layout.txt`).
//!
//! - **Interfaces.** In C every AMF interface is a struct holding a pointer to a `...Vtbl` struct
//!   of `stdcall` function pointers that take the object first (`core/Platform.h`; `system` on
//!   x64). A vtable is declared with the slots bsp-encode calls; the slots between them are
//!   padding of pointer size, so the called slots sit at the header's offsets and the struct has
//!   the header's size.
//! - **Reference counts.** An object handed out through an out pointer carries one reference,
//!   which its holder gives back with `Release` (`super::object`). A plane from `GetPlaneAt` is
//!   the surface's own and is not released.
//! - **Variants.** `AMFVariantStruct` is a type tag and a 16-byte union, passed to `SetProperty`
//!   by value and filled by `GetProperty`.

use std::ffi::c_void;

/// `AMF_RESULT`, a C enum.
pub type AmfResult = i32;

pub const AMF_OK: AmfResult = 0;
pub const AMF_NOT_SUPPORTED: AmfResult = 10;
pub const AMF_EOF: AmfResult = 23;
pub const AMF_REPEAT: AmfResult = 24;
pub const AMF_INPUT_FULL: AmfResult = 25;
pub const AMF_CODEC_NOT_SUPPORTED: AmfResult = 30;
pub const AMF_ENCODER_NOT_PRESENT: AmfResult = 36;
pub const AMF_NEED_MORE_INPUT: AmfResult = 44;

/// `AMF_FULL_VERSION` of the vendored headers: 1.5.3.0, 16 bits per part.
pub const AMF_FULL_VERSION: u64 = (1 << 48) | (5 << 32) | (3 << 16);

/// `AMF_VARIANT_TYPE` values.
pub const AMF_VARIANT_BOOL: i32 = 1;
pub const AMF_VARIANT_INT64: i32 = 2;
pub const AMF_VARIANT_SIZE: i32 = 5;
pub const AMF_VARIANT_RATE: i32 = 7;
pub const AMF_VARIANT_INTERFACE: i32 = 12;

/// `AMF_SURFACE_FORMAT` values.
pub const AMF_SURFACE_NV12: i32 = 1;
pub const AMF_SURFACE_P010: i32 = 10;
pub const AMF_SURFACE_GRAY32: i32 = 18;
/// `AMF_MEMORY_TYPE` host memory.
pub const AMF_MEMORY_HOST: i32 = 1;
/// `AMF_SURFACE_USAGE_BITS` and `AMF_MEMORY_CPU_ACCESS_BITS` for `AllocSurfaceEx`; the default
/// bits are C enum values with the sign bit set, which the slot takes as 32-bit flags.
pub const AMF_SURFACE_USAGE_DEFAULT: i32 = i32::MIN;
pub const AMF_SURFACE_USAGE_LINEAR: i32 = 0x20;
pub const AMF_MEMORY_CPU_DEFAULT: i32 = i32::MIN;
/// `AMF_DX_VERSION` for `InitDX11`.
pub const AMF_DX11_0: i32 = 110;

/// `AMFGuid`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AmfGuid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

/// `IID_AMFBuffer()`.
pub const IID_AMF_BUFFER: AmfGuid = AmfGuid {
    data1: 0xb04b_7248,
    data2: 0xb6f0,
    data3: 0x4321,
    data4: [0xb6, 0x91, 0xba, 0xa4, 0x74, 0x0f, 0x9f, 0xcb],
};

/// `IID_AMFContext1()`.
pub const IID_AMF_CONTEXT1: AmfGuid = AmfGuid {
    data1: 0xd9e9_f868,
    data2: 0x6220,
    data3: 0x44c6,
    data4: [0xa2, 0x2f, 0x7c, 0xd6, 0xda, 0xc6, 0x86, 0x46],
};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AmfSize {
    pub width: i32,
    pub height: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AmfRate {
    pub num: u32,
    pub den: u32,
}

/// The union of `AMFVariantStruct`; 16 bytes, the size of its largest members (a rectangle, a
/// four-float vector).
#[repr(C)]
#[derive(Clone, Copy)]
pub union VariantValue {
    pub int64: i64,
    pub boolean: u8,
    pub interface: *mut Interface,
    pub size: AmfSize,
    pub rate: AmfRate,
    _space: [u64; 2],
}

/// `AMFVariantStruct`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AmfVariant {
    pub kind: i32,
    pub value: VariantValue,
}

impl AmfVariant {
    /// `AMF_VARIANT_EMPTY`, what `GetProperty` fills.
    pub const fn empty() -> Self {
        Self { kind: 0, value: VariantValue { _space: [0; 2] } }
    }

    pub const fn int(value: i64) -> Self {
        let mut variant = Self::empty();
        variant.kind = AMF_VARIANT_INT64;
        variant.value.int64 = value;
        variant
    }

    pub fn boolean(value: bool) -> Self {
        let mut variant = Self::empty();
        variant.kind = AMF_VARIANT_BOOL;
        variant.value.boolean = u8::from(value);
        variant
    }

    pub const fn size(width: i32, height: i32) -> Self {
        let mut variant = Self::empty();
        variant.kind = AMF_VARIANT_SIZE;
        variant.value.size = AmfSize { width, height };
        variant
    }

    pub const fn rate(num: u32, den: u32) -> Self {
        let mut variant = Self::empty();
        variant.kind = AMF_VARIANT_RATE;
        variant.value.rate = AmfRate { num, den };
        variant
    }

    /// An interface value that holds no reference of its own: `SetProperty` takes its own.
    pub const fn interface(object: *mut Interface) -> Self {
        let mut variant = Self::empty();
        variant.kind = AMF_VARIANT_INTERFACE;
        variant.value.interface = object;
        variant
    }
}

type Pad = usize;

/// `AMFInterface`: what an interface value of a variant points at.
#[repr(C)]
pub struct Interface {
    pub vtbl: *const InterfaceVtbl,
}

#[repr(C)]
pub struct InterfaceVtbl {
    _acquire: Pad,
    pub release: unsafe extern "system" fn(*mut Interface) -> i32,
    pub query_interface:
        unsafe extern "system" fn(*mut Interface, *const AmfGuid, *mut *mut c_void) -> AmfResult,
}

/// `AMFFactory`, the runtime's one static factory; it has no reference count.
#[repr(C)]
pub struct Factory {
    pub vtbl: *const FactoryVtbl,
}

#[repr(C)]
pub struct FactoryVtbl {
    pub create_context: unsafe extern "system" fn(*mut Factory, *mut *mut Context) -> AmfResult,
    pub create_component: unsafe extern "system" fn(
        *mut Factory,
        *mut Context,
        *const u16,
        *mut *mut Component,
    ) -> AmfResult,
    _cache_debug_trace_programs: [Pad; 5],
}

/// `AMFContext`.
#[repr(C)]
pub struct Context {
    pub vtbl: *const ContextVtbl,
}

#[repr(C)]
pub struct ContextVtbl {
    _acquire: Pad,
    pub release: unsafe extern "system" fn(*mut Context) -> i32,
    pub query_interface:
        unsafe extern "system" fn(*mut Context, *const AmfGuid, *mut *mut c_void) -> AmfResult,
    _storage: [Pad; 10],
    pub terminate: unsafe extern "system" fn(*mut Context) -> AmfResult,
    _dx9: [Pad; 4],
    pub init_dx11: unsafe extern "system" fn(*mut Context, *mut c_void, i32) -> AmfResult,
    _dx11_opencl_opengl_xv_gralloc_buffer: [Pad; 25],
    pub alloc_surface:
        unsafe extern "system" fn(*mut Context, i32, i32, i32, i32, *mut *mut Surface) -> AmfResult,
    _audio_host_dx9: [Pad; 4],
    pub create_surface_from_dx11_native: unsafe extern "system" fn(
        *mut Context,
        *mut c_void,
        *mut *mut Surface,
        *mut c_void,
    ) -> AmfResult,
    _opengl_gralloc_opencl_compute: [Pad; 5],
}

/// `AMFContext1`, which extends `AMFContext`: its vtable starts with [`ContextVtbl`]'s slots.
#[repr(C)]
pub struct Context1 {
    pub vtbl: *const Context1Vtbl,
}

#[repr(C)]
pub struct Context1Vtbl {
    _acquire: Pad,
    pub release: unsafe extern "system" fn(*mut Context1) -> i32,
    _context_and_buffers: [Pad; 55],
    pub alloc_surface_ex: unsafe extern "system" fn(
        *mut Context1,
        i32,
        i32,
        i32,
        i32,
        i32,
        i32,
        *mut *mut Surface,
    ) -> AmfResult,
    _vulkan: [Pad; 7],
}

/// `AMFComponent`.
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
    pub get_property:
        unsafe extern "system" fn(*mut Component, *const u16, *mut AmfVariant) -> AmfResult,
    _storage_and_property_info: [Pad; 12],
    pub init: unsafe extern "system" fn(*mut Component, i32, i32, i32) -> AmfResult,
    _re_init: Pad,
    pub terminate: unsafe extern "system" fn(*mut Component) -> AmfResult,
    pub drain: unsafe extern "system" fn(*mut Component) -> AmfResult,
    _flush: Pad,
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
    _query_interface_and_set: [Pad; 2],
    pub get_property:
        unsafe extern "system" fn(*mut Caps, *const u16, *mut AmfVariant) -> AmfResult,
    _storage_and_acceleration: [Pad; 9],
    pub get_input_caps: unsafe extern "system" fn(*mut Caps, *mut *mut IoCaps) -> AmfResult,
    _output_caps: Pad,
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

/// `AMFSurface`.
#[repr(C)]
pub struct Surface {
    pub vtbl: *const SurfaceVtbl,
}

#[repr(C)]
pub struct SurfaceVtbl {
    _acquire: Pad,
    pub release: unsafe extern "system" fn(*mut Surface) -> i32,
    _query_interface: Pad,
    pub set_property: unsafe extern "system" fn(*mut Surface, *const u16, AmfVariant) -> AmfResult,
    _storage: [Pad; 9],
    pub get_memory_type: unsafe extern "system" fn(*mut Surface) -> i32,
    _duplicate: Pad,
    pub convert: unsafe extern "system" fn(*mut Surface, i32) -> AmfResult,
    _interop_type_reusable: [Pad; 3],
    pub set_pts: unsafe extern "system" fn(*mut Surface, i64),
    _pts_duration_format_count: [Pad; 5],
    pub get_plane_at: unsafe extern "system" fn(*mut Surface, usize) -> *mut Plane,
    _planes_and_observers: [Pad; 7],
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
    _pixel_size_offsets_sizes: [Pad; 5],
    pub get_h_pitch: unsafe extern "system" fn(*mut Plane) -> i32,
    _v_pitch_tiled: [Pad; 2],
}

/// `AMFData`, what `QueryOutput` hands out.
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
    _set_property: Pad,
    pub get_property:
        unsafe extern "system" fn(*mut Data, *const u16, *mut AmfVariant) -> AmfResult,
    _storage_and_data: [Pad; 18],
}

/// `AMFBuffer`, an encoded packet.
#[repr(C)]
pub struct Buffer {
    pub vtbl: *const BufferVtbl,
}

#[repr(C)]
pub struct BufferVtbl {
    _acquire: Pad,
    pub release: unsafe extern "system" fn(*mut Buffer) -> i32,
    _interface_storage_data_set_size: [Pad; 22],
    pub get_size: unsafe extern "system" fn(*mut Buffer) -> usize,
    pub get_native: unsafe extern "system" fn(*mut Buffer) -> *mut c_void,
    _observers: [Pad; 2],
}

/// `AMFInit_Fn`, `cdecl`.
pub type FnInit = unsafe extern "C" fn(u64, *mut *mut Factory) -> AmfResult;
/// `AMFQueryVersion_Fn`, `cdecl`.
pub type FnQueryVersion = unsafe extern "C" fn(*mut u64) -> AmfResult;
