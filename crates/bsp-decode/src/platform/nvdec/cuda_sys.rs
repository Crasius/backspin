//! The CUDA driver API items the player calls, transcribed from `vendor/nvdec/dynlink_cuda.h`
//! (nv-codec-headers `n13.1.15.0`). The rules of `cuvid_sys` apply: only what is called is
//! declared, a C enum is a `u32` (MSVC enums are 32-bit `int`, every value used is non-negative),
//! and `layout_tests` checks every size, alignment, offset and constant against the C compiler's
//! view of the header.

use std::ffi::c_void;

/// `CUresult`.
pub(crate) type CuResult = u32;
/// `CUdevice`: a device ordinal.
pub(crate) type CuDevice = i32;
/// `CUdeviceptr` on 64-bit Windows.
pub(crate) type CuDevicePtr = u64;
/// `CUcontext`, `CUstream`, `CUarray`, `CUgraphicsResource`: opaque driver handles.
pub(crate) type CuContext = *mut c_void;
pub(crate) type CuStream = *mut c_void;
pub(crate) type CuArray = *mut c_void;
pub(crate) type CuGraphicsResource = *mut c_void;

pub(crate) const CUDA_SUCCESS: CuResult = 0;
/// The scheduling flag of the primary context: a wait for the GPU sleeps instead of spinning.
pub(crate) const CU_CTX_SCHED_BLOCKING_SYNC: u32 = 4;
/// `CUmemorytype`.
pub(crate) const CU_MEMORYTYPE_HOST: u32 = 1;
pub(crate) const CU_MEMORYTYPE_DEVICE: u32 = 2;
pub(crate) const CU_MEMORYTYPE_ARRAY: u32 = 3;
/// `CUgraphicsRegisterFlags`: CUDA only writes the registered texture and overwrites it whole.
pub(crate) const CU_GRAPHICS_REGISTER_FLAGS_WRITE_DISCARD: u32 = 2;
/// `CUGLDeviceList`: every CUDA device the current GL context runs on.
pub(crate) const CU_GL_DEVICE_LIST_ALL: u32 = 1;
/// `CU_STREAM_NON_BLOCKING`: the stream does not wait for the legacy default stream.
pub(crate) const CU_STREAM_NON_BLOCKING: u32 = 1;

/// `CUDA_MEMCPY2D`.
#[repr(C)]
pub(crate) struct CudaMemcpy2d {
    pub src_x_in_bytes: usize,
    pub src_y: usize,
    pub src_memory_type: u32,
    pub src_host: *const c_void,
    pub src_device: CuDevicePtr,
    pub src_array: CuArray,
    pub src_pitch: usize,
    pub dst_x_in_bytes: usize,
    pub dst_y: usize,
    pub dst_memory_type: u32,
    pub dst_host: *mut c_void,
    pub dst_device: CuDevicePtr,
    pub dst_array: CuArray,
    pub dst_pitch: usize,
    pub width_in_bytes: usize,
    pub height: usize,
}

impl CudaMemcpy2d {
    /// A copy that moves nothing; the caller sets source, destination and extent.
    pub(crate) fn empty() -> Self {
        Self {
            src_x_in_bytes: 0,
            src_y: 0,
            src_memory_type: 0,
            src_host: std::ptr::null(),
            src_device: 0,
            src_array: std::ptr::null_mut(),
            src_pitch: 0,
            dst_x_in_bytes: 0,
            dst_y: 0,
            dst_memory_type: 0,
            dst_host: std::ptr::null_mut(),
            dst_device: 0,
            dst_array: std::ptr::null_mut(),
            dst_pitch: 0,
            width_in_bytes: 0,
            height: 0,
        }
    }
}

// The entry points, as the header's `t<name>` typedefs declare them; `CUDAAPI` is `__stdcall`,
// the `system` ABI on x64.
pub(crate) type FnInit = unsafe extern "system" fn(flags: u32) -> CuResult;
/// `cuD3D11GetDevice` (`dynlink_cuda.h`): the CUDA device of a DXGI adapter (`IDXGIAdapter*`).
pub(crate) type FnD3d11GetDevice =
    unsafe extern "system" fn(*mut CuDevice, adapter: *mut c_void) -> CuResult;
pub(crate) type FnDeviceGetName =
    unsafe extern "system" fn(name: *mut std::ffi::c_char, len: i32, CuDevice) -> CuResult;
pub(crate) type FnPrimaryCtxRetain =
    unsafe extern "system" fn(*mut CuContext, CuDevice) -> CuResult;
pub(crate) type FnPrimaryCtxRelease = unsafe extern "system" fn(CuDevice) -> CuResult;
pub(crate) type FnPrimaryCtxSetFlags = unsafe extern "system" fn(CuDevice, flags: u32) -> CuResult;
pub(crate) type FnCtxPushCurrent = unsafe extern "system" fn(CuContext) -> CuResult;
pub(crate) type FnCtxPopCurrent = unsafe extern "system" fn(*mut CuContext) -> CuResult;
pub(crate) type FnMemAllocPitch = unsafe extern "system" fn(
    *mut CuDevicePtr,
    pitch: *mut usize,
    width_in_bytes: usize,
    height: usize,
    element_size_bytes: u32,
) -> CuResult;
pub(crate) type FnMemFree = unsafe extern "system" fn(CuDevicePtr) -> CuResult;
pub(crate) type FnMemHostAlloc =
    unsafe extern "system" fn(*mut *mut c_void, bytesize: usize, flags: u32) -> CuResult;
pub(crate) type FnMemFreeHost = unsafe extern "system" fn(*mut c_void) -> CuResult;
pub(crate) type FnMemcpy2d = unsafe extern "system" fn(*const CudaMemcpy2d) -> CuResult;
pub(crate) type FnMemcpy2dAsync =
    unsafe extern "system" fn(*const CudaMemcpy2d, CuStream) -> CuResult;
pub(crate) type FnStreamCreate = unsafe extern "system" fn(*mut CuStream, flags: u32) -> CuResult;
pub(crate) type FnStreamSynchronize = unsafe extern "system" fn(CuStream) -> CuResult;
pub(crate) type FnStreamDestroy = unsafe extern "system" fn(CuStream) -> CuResult;
pub(crate) type FnGlGetDevices = unsafe extern "system" fn(
    count: *mut u32,
    devices: *mut CuDevice,
    capacity: u32,
    list: u32,
) -> CuResult;
pub(crate) type FnGraphicsGlRegisterImage = unsafe extern "system" fn(
    *mut CuGraphicsResource,
    image: u32,
    target: u32,
    flags: u32,
) -> CuResult;
pub(crate) type FnGraphicsUnregisterResource =
    unsafe extern "system" fn(CuGraphicsResource) -> CuResult;
pub(crate) type FnGraphicsMapResources =
    unsafe extern "system" fn(count: u32, *mut CuGraphicsResource, CuStream) -> CuResult;
pub(crate) type FnGraphicsSubResourceGetMappedArray = unsafe extern "system" fn(
    *mut CuArray,
    CuGraphicsResource,
    array_index: u32,
    mip_level: u32,
) -> CuResult;
