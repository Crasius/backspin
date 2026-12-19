//! Loading `nvEncodeAPI64.dll`, the NVENC runtime that ships with the NVIDIA driver.
//!
//! - The DLL is loaded from System32 only (`LOAD_LIBRARY_SEARCH_SYSTEM32`), so no copy in the
//!   working directory or on `PATH` can stand in for the driver's.
//! - `NvEncodeAPIGetMaxSupportedVersion` must report at least the header's API version (13.1);
//!   the structs of a newer header do not match an older driver, so an older one is a typed
//!   `DriverTooOld` error, not a fallback.
//! - `NvEncodeAPICreateInstance` fills the function list; every entry bsp-encode calls is checked
//!   once here, so the calls on the hot path need no null checks.

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{PCSTR, s, w};

use super::nvenc_sys::{
    FnAsyncEvent, FnCreateBitstreamBuffer, FnCreateInstance, FnDestroyEncoder, FnEncodePicture,
    FnGetEncodeCaps, FnGetEncodeGuidCount, FnGetEncodeGuids, FnGetEncodePresetConfigEx,
    FnGetLastErrorString, FnGetMaxSupportedVersion, FnGetSequenceParams, FnInitializeEncoder,
    FnLockBitstream, FnMapInputResource, FnOpenEncodeSessionEx, FnReconfigureEncoder,
    FnRegisterResource, FnWithPointer, NV_ENC_SUCCESS, NV_ENCODE_API_FUNCTION_LIST_VER,
    NVENCAPI_MAJOR_VERSION, NVENCAPI_MINOR_VERSION, NvEncodeApiFunctionList, Zeroable,
};
use bsp_model::control::EncoderBackend;

use super::status::named;
use crate::error::EncodeError;

/// An NVENC API version, `major.minor`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct ApiVersion {
    major: u32,
    minor: u32,
}

impl std::fmt::Display for ApiVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// The API version the vendored header declares.
pub(super) const HEADER_VERSION: ApiVersion =
    ApiVersion { major: NVENCAPI_MAJOR_VERSION, minor: NVENCAPI_MINOR_VERSION };

/// The NVENC entry points bsp-encode calls, each checked non-null.
#[derive(Clone, Copy)]
pub(super) struct NvencApi {
    pub open_encode_session_ex: FnOpenEncodeSessionEx,
    pub get_encode_guid_count: FnGetEncodeGuidCount,
    pub get_encode_guids: FnGetEncodeGuids,
    pub get_encode_caps: FnGetEncodeCaps,
    pub get_encode_preset_config_ex: FnGetEncodePresetConfigEx,
    pub initialize_encoder: FnInitializeEncoder,
    pub create_bitstream_buffer: FnCreateBitstreamBuffer,
    pub destroy_bitstream_buffer: FnWithPointer,
    pub encode_picture: FnEncodePicture,
    pub lock_bitstream: FnLockBitstream,
    pub unlock_bitstream: FnWithPointer,
    pub get_sequence_params: FnGetSequenceParams,
    pub register_async_event: FnAsyncEvent,
    pub unregister_async_event: FnAsyncEvent,
    pub map_input_resource: FnMapInputResource,
    pub unmap_input_resource: FnWithPointer,
    pub destroy_encoder: FnDestroyEncoder,
    pub register_resource: FnRegisterResource,
    pub unregister_resource: FnWithPointer,
    pub reconfigure_encoder: FnReconfigureEncoder,
    pub get_last_error_string: FnGetLastErrorString,
}

/// The loaded DLL and its checked entry points. It must outlive every session that calls them
/// (the field order of `Session`).
pub(super) struct NvencLibrary {
    pub(super) api: NvencApi,
    _module: Module,
}

impl NvencLibrary {
    pub(super) fn load() -> Result<Self, EncodeError> {
        let module = Module::load()?;
        check_driver_version(&module)?;
        let api = create_instance(&module)?;
        Ok(Self { api, _module: module })
    }
}

/// The module handle, freed on drop.
struct Module(HMODULE);

impl Module {
    fn load() -> Result<Self, EncodeError> {
        // SAFETY: a constant, NUL-terminated file name; the flag limits the search to System32.
        // The handle is owned by the returned `Module` and freed once in `drop`.
        let handle = unsafe {
            LoadLibraryExW(w!("nvEncodeAPI64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
        }
        .map_err(|e| EncodeError::RuntimeMissing {
            backend: EncoderBackend::Nvenc,
            detail: format!(
                "nvEncodeAPI64.dll could not be loaded from System32 (no NVIDIA driver?): {}",
                e.message()
            ),
        })?;
        Ok(Self(handle))
    }

    fn proc(
        &self,
        name: PCSTR,
        label: &'static str,
    ) -> Result<unsafe extern "system" fn() -> isize, EncodeError> {
        // SAFETY: `self.0` is the loaded DLL and `name` a constant NUL-terminated string.
        let proc = unsafe { GetProcAddress(self.0, name) };
        proc.ok_or(EncodeError::EntryPointMissing { backend: EncoderBackend::Nvenc, name: label })
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: the handle came from LoadLibraryExW and is freed only here.
        let freed = unsafe { FreeLibrary(self.0) };
        // Failing to unload leaves the DLL mapped until the process exits; nothing else to do.
        let _stays_loaded_on_failure = freed;
    }
}

fn check_driver_version(module: &Module) -> Result<(), EncodeError> {
    let name = "NvEncodeAPIGetMaxSupportedVersion";
    let proc = module.proc(s!("NvEncodeAPIGetMaxSupportedVersion"), name)?;
    // SAFETY: the header declares this export as `NVENCSTATUS NVENCAPI (uint32_t*)`; `NVENCAPI`
    // is `__stdcall`, which is the `system` ABI on x64.
    let get_max = unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, FnGetMaxSupportedVersion>(proc)
    };
    let mut packed = 0_u32;
    // SAFETY: the pointer is a valid, aligned local the call fills.
    let status = unsafe { get_max(&raw mut packed) };
    if status != NV_ENC_SUCCESS {
        return Err(sessionless_error(name, status));
    }
    // "The 4 least significant bits indicate the minor version and the rest the major."
    let driver = ApiVersion { major: packed >> 4, minor: packed & 0xf };
    if driver < HEADER_VERSION {
        return Err(EncodeError::DriverTooOld {
            backend: EncoderBackend::Nvenc,
            detail: format!(
                "the NVIDIA driver supports NVENC API {driver}, Backspin needs {HEADER_VERSION}"
            ),
        });
    }
    Ok(())
}

fn create_instance(module: &Module) -> Result<NvencApi, EncodeError> {
    let name = "NvEncodeAPICreateInstance";
    let proc = module.proc(s!("NvEncodeAPICreateInstance"), name)?;
    // SAFETY: the header declares this export as
    // `NVENCSTATUS NVENCAPI (NV_ENCODE_API_FUNCTION_LIST*)`, the `system` ABI on x64.
    let create = unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, FnCreateInstance>(proc)
    };
    let mut list = NvEncodeApiFunctionList::zeroed();
    list.version = NV_ENCODE_API_FUNCTION_LIST_VER;
    // SAFETY: `list` is a zeroed function list of the header's layout (the layout test checks
    // it) with its version set, as the call requires.
    let status = unsafe { create(&raw mut list) };
    if status != NV_ENC_SUCCESS {
        return Err(sessionless_error(name, status));
    }
    typed_api(&list)
}

fn required<T>(entry: Option<T>, name: &'static str) -> Result<T, EncodeError> {
    entry.ok_or(EncodeError::EntryPointMissing { backend: EncoderBackend::Nvenc, name })
}

fn typed_api(list: &NvEncodeApiFunctionList) -> Result<NvencApi, EncodeError> {
    let l = list;
    Ok(NvencApi {
        open_encode_session_ex: required(l.nv_enc_open_encode_session_ex, "OpenEncodeSessionEx")?,
        get_encode_guid_count: required(l.nv_enc_get_encode_guid_count, "GetEncodeGUIDCount")?,
        get_encode_guids: required(l.nv_enc_get_encode_guids, "GetEncodeGUIDs")?,
        get_encode_caps: required(l.nv_enc_get_encode_caps, "GetEncodeCaps")?,
        get_encode_preset_config_ex: required(
            l.nv_enc_get_encode_preset_config_ex,
            "GetEncodePresetConfigEx",
        )?,
        initialize_encoder: required(l.nv_enc_initialize_encoder, "InitializeEncoder")?,
        create_bitstream_buffer: required(
            l.nv_enc_create_bitstream_buffer,
            "CreateBitstreamBuffer",
        )?,
        destroy_bitstream_buffer: required(
            l.nv_enc_destroy_bitstream_buffer,
            "DestroyBitstreamBuffer",
        )?,
        encode_picture: required(l.nv_enc_encode_picture, "EncodePicture")?,
        lock_bitstream: required(l.nv_enc_lock_bitstream, "LockBitstream")?,
        unlock_bitstream: required(l.nv_enc_unlock_bitstream, "UnlockBitstream")?,
        get_sequence_params: required(l.nv_enc_get_sequence_params, "GetSequenceParams")?,
        register_async_event: required(l.nv_enc_register_async_event, "RegisterAsyncEvent")?,
        unregister_async_event: required(l.nv_enc_unregister_async_event, "UnregisterAsyncEvent")?,
        map_input_resource: required(l.nv_enc_map_input_resource, "MapInputResource")?,
        unmap_input_resource: required(l.nv_enc_unmap_input_resource, "UnmapInputResource")?,
        destroy_encoder: required(l.nv_enc_destroy_encoder, "DestroyEncoder")?,
        register_resource: required(l.nv_enc_register_resource, "RegisterResource")?,
        unregister_resource: required(l.nv_enc_unregister_resource, "UnregisterResource")?,
        reconfigure_encoder: required(l.nv_enc_reconfigure_encoder, "ReconfigureEncoder")?,
        get_last_error_string: required(l.nv_enc_get_last_error_string, "GetLastErrorString")?,
    })
}

/// An error for a failed call made before a session exists, so there is no last-error string.
pub(super) fn sessionless_error(call: &'static str, status: u32) -> EncodeError {
    EncodeError::Backend {
        backend: EncoderBackend::Nvenc,
        call,
        status: named(status),
        detail: String::from("no session yet"),
    }
}
