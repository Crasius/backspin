//! Loading the NVIDIA driver's `nvcuda.dll` (the CUDA driver API) and `nvcuvid.dll` (NVDEC), as
//! bsp-encode loads `nvEncodeAPI64.dll` (`platform/nvenc/library.rs` there; the app may not link
//! bsp-encode, RL006, so the pattern is copied).
//!
//! - Both DLLs are loaded from System32 only (`LOAD_LIBRARY_SEARCH_SYSTEM32`), so no copy in the
//!   working directory or on `PATH` can stand in for the driver's.
//! - Every entry point the decoder calls is resolved once here, so no call needs a null check.
//!   The export names are those of nv-codec-headers' `dynlink_loader.h` (the `_v2` names where it
//!   loads them).
//! - `cuInit` runs once. CUDA cannot be initialised again in a process after its DLL unloads, so
//!   the DLLs stay loaded for the life of the process; what a clip makes of them (context,
//!   decoder, memory) is freed with the clip (module doc of `nvdec`).
//! - A DLL that is missing, an entry point an old driver lacks, or a `cuInit` that fails (no
//!   NVIDIA GPU) is a [`LoadError`]: the clip does not play and says so
//!   (`DecodeError::Runtime`); nothing decodes in its place.

use std::sync::OnceLock;

use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::core::{PCSTR, PCWSTR};
use windows_sys::{s, w};

use super::cuda_sys::{
    CUDA_SUCCESS, CuResult, FnCtxPopCurrent, FnCtxPushCurrent, FnD3d11GetDevice, FnDeviceGetName,
    FnGlGetDevices, FnGraphicsGlRegisterImage, FnGraphicsMapResources,
    FnGraphicsSubResourceGetMappedArray, FnGraphicsUnregisterResource, FnInit, FnMemAllocPitch,
    FnMemFree, FnMemFreeHost, FnMemHostAlloc, FnMemcpy2d, FnMemcpy2dAsync, FnPrimaryCtxRelease,
    FnPrimaryCtxRetain, FnPrimaryCtxSetFlags, FnStreamCreate, FnStreamDestroy, FnStreamSynchronize,
};
use super::cuvid_sys::{
    FnCreateDecoder, FnCreateVideoParser, FnDecodePicture, FnDestroyDecoder, FnDestroyVideoParser,
    FnGetDecoderCaps, FnMapVideoFrame64, FnParseVideoData, FnUnmapVideoFrame64,
};

/// Why the driver's decode API is not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LoadError {
    /// The DLL did not load from System32: no NVIDIA driver.
    Missing(&'static str),
    /// The driver lacks an entry point the decoder calls: too old.
    EntryPoint(&'static str),
    /// `cuInit` failed, with its `CUresult` (100: no CUDA device).
    Init(CuResult),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(dll) => write!(f, "{dll} did not load"),
            Self::EntryPoint(name) => write!(f, "the driver has no {name}"),
            Self::Init(code) => write!(f, "cuInit failed with CUresult {code}"),
        }
    }
}

/// A loaded module; never freed (module doc).
struct Module(HMODULE);

impl Module {
    fn load(name: PCWSTR, label: &'static str) -> Result<Self, LoadError> {
        // SAFETY: a constant, NUL-terminated file name; the flag limits the search to System32.
        let handle =
            unsafe { LoadLibraryExW(name, std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if handle.is_null() {
            return Err(LoadError::Missing(label));
        }
        Ok(Self(handle))
    }

    /// The export `name` as `T`.
    ///
    /// # Safety
    /// `T` must be the `unsafe extern "system" fn` type the header declares for the export.
    unsafe fn entry<T: Copy>(&self, name: PCSTR, label: &'static str) -> Result<T, LoadError> {
        const { assert!(size_of::<T>() == size_of::<unsafe extern "system" fn() -> isize>()) };
        // SAFETY: `self.0` is a loaded module and `name` a constant NUL-terminated string.
        let proc = unsafe { GetProcAddress(self.0, name) };
        let proc = proc.ok_or(LoadError::EntryPoint(label))?;
        // SAFETY: both are function pointers of the same size (checked above); the caller
        // guarantees that `T` is the export's real signature.
        Ok(unsafe { std::mem::transmute_copy::<unsafe extern "system" fn() -> isize, T>(&proc) })
    }
}

/// Declares [`Api`] and its loader from `field: Type = module "export",` lines.
macro_rules! api {
    ($cuda:ident, $cuvid:ident; $($field:ident: $ty:ty = $module:ident $name:literal,)*) => {
        /// The entry points the decoder calls, each resolved.
        pub(crate) struct Api {
            $(pub $field: $ty,)*
        }

        impl Api {
            fn resolve($cuda: &Module, $cuvid: &Module) -> Result<Self, LoadError> {
                $(
                    // SAFETY: the type alias is the header's typedef for this export
                    // (`cuda_sys`, `cuvid_sys`).
                    let $field = unsafe { $module.entry::<$ty>(s!($name), $name) }?;
                )*
                Ok(Self { $($field,)* })
            }
        }
    };
}

api! {
    cuda, cuvid;
    init: FnInit = cuda "cuInit",
    d3d11_get_device: FnD3d11GetDevice = cuda "cuD3D11GetDevice",
    device_get_name: FnDeviceGetName = cuda "cuDeviceGetName",
    primary_ctx_retain: FnPrimaryCtxRetain = cuda "cuDevicePrimaryCtxRetain",
    primary_ctx_release: FnPrimaryCtxRelease = cuda "cuDevicePrimaryCtxRelease",
    primary_ctx_set_flags: FnPrimaryCtxSetFlags = cuda "cuDevicePrimaryCtxSetFlags",
    ctx_push_current: FnCtxPushCurrent = cuda "cuCtxPushCurrent_v2",
    ctx_pop_current: FnCtxPopCurrent = cuda "cuCtxPopCurrent_v2",
    mem_alloc_pitch: FnMemAllocPitch = cuda "cuMemAllocPitch_v2",
    mem_free: FnMemFree = cuda "cuMemFree_v2",
    mem_host_alloc: FnMemHostAlloc = cuda "cuMemHostAlloc",
    mem_free_host: FnMemFreeHost = cuda "cuMemFreeHost",
    memcpy_2d: FnMemcpy2d = cuda "cuMemcpy2D_v2",
    memcpy_2d_async: FnMemcpy2dAsync = cuda "cuMemcpy2DAsync_v2",
    stream_create: FnStreamCreate = cuda "cuStreamCreate",
    stream_synchronize: FnStreamSynchronize = cuda "cuStreamSynchronize",
    stream_destroy: FnStreamDestroy = cuda "cuStreamDestroy_v2",
    gl_get_devices: FnGlGetDevices = cuda "cuGLGetDevices_v2",
    graphics_gl_register_image: FnGraphicsGlRegisterImage = cuda "cuGraphicsGLRegisterImage",
    graphics_unregister_resource: FnGraphicsUnregisterResource =
        cuda "cuGraphicsUnregisterResource",
    graphics_map_resources: FnGraphicsMapResources = cuda "cuGraphicsMapResources",
    graphics_unmap_resources: FnGraphicsMapResources = cuda "cuGraphicsUnmapResources",
    graphics_sub_resource_get_mapped_array: FnGraphicsSubResourceGetMappedArray =
        cuda "cuGraphicsSubResourceGetMappedArray",
    get_decoder_caps: FnGetDecoderCaps = cuvid "cuvidGetDecoderCaps",
    create_decoder: FnCreateDecoder = cuvid "cuvidCreateDecoder",
    destroy_decoder: FnDestroyDecoder = cuvid "cuvidDestroyDecoder",
    decode_picture: FnDecodePicture = cuvid "cuvidDecodePicture",
    map_video_frame: FnMapVideoFrame64 = cuvid "cuvidMapVideoFrame64",
    unmap_video_frame: FnUnmapVideoFrame64 = cuvid "cuvidUnmapVideoFrame64",
    create_video_parser: FnCreateVideoParser = cuvid "cuvidCreateVideoParser",
    parse_video_data: FnParseVideoData = cuvid "cuvidParseVideoData",
    destroy_video_parser: FnDestroyVideoParser = cuvid "cuvidDestroyVideoParser",
}

/// The driver's API, loaded and initialised at the first call (module doc).
pub(crate) fn api() -> Result<&'static Api, LoadError> {
    static API: OnceLock<Result<Api, LoadError>> = OnceLock::new();
    API.get_or_init(load).as_ref().map_err(|error| *error)
}

fn load() -> Result<Api, LoadError> {
    let cuda = Module::load(w!("nvcuda.dll"), "nvcuda.dll")?;
    let cuvid = Module::load(w!("nvcuvid.dll"), "nvcuvid.dll")?;
    let api = Api::resolve(&cuda, &cuvid)?;
    // SAFETY: `cuInit` takes only its flags, which must be 0.
    let status = unsafe { (api.init)(0) };
    if status != CUDA_SUCCESS {
        return Err(LoadError::Init(status));
    }
    Ok(api)
}
