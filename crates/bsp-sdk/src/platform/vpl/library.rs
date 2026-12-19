//! Finding and loading Intel's oneVPL GPU runtime `libmfx64-gen.dll`, without libvpl's
//! dispatcher.
//!
//! - **The lookup** is the dispatcher's low-latency one (`libvpl/src/windows/
//!   mfx_driver_store_loader.cpp:50-150`): the present devices of the display
//!   class through cfgmgr32, the instance whose id carries `VEN_8086` and the adapter's PCI device
//!   id after `DEV_`, its software key, and the value `DriverStorePathForVPL`. cfgmgr32 and the
//!   registry are system imports of the binary; nothing here loads them. The legacy value
//!   `DriverStorePathForMediaSDK` is not read: a GPU with only the Media SDK runtime records
//!   nothing.
//! - **The folder** becomes a [`DriverStorePath`] only through [`DriverStorePath::vetted`], a pure
//!   function: an absolute drive path without `.` or `..`, below `<system
//!   directory>\DriverStore\FileRepository\`, and nothing else. The file name is the literal
//!   `libmfx64-gen.dll`.
//! - **One call loads it**: `LoadLibraryExW` with the full path and `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR
//!   | LOAD_LIBRARY_SEARCH_SYSTEM32`, so the runtime's own dependencies come from its folder, then
//!   System32 \[docs\]; the exe's folder, the current directory and the `PATH`
//!   are never searched. repo-lint RL018 lists this file in `DRIVER_STORE_LOADERS` and proves it:
//!   one load, its arguments name `DriverStorePath` and both flags, and the file names no way to
//!   another folder.
//! - **The functions** are resolved with `GetProcAddress` by their literal names into [`Api`], the
//!   function table every call goes through, which is also the seam for the fake runtime of the
//!   tests (`VplLibrary::fake`). The decoder's exports are a table of their own ([`DecodeApi`]),
//!   resolved from the same module by [`VplLibrary::decoder`], so the encoder resolves nothing it
//!   does not call.
//! - A missing runtime, a folder that does not vet and a failed load are
//!   `RuntimeError::Missing`; a missing export is `RuntimeError::EntryPointMissing`.

use std::ffi::c_void;

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GETIDLIST_FILTER_CLASS, CM_GETIDLIST_FILTER_PRESENT, CM_Get_Device_ID_List_SizeW,
    CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CM_Open_DevNode_Key,
    CM_REGISTRY_SOFTWARE, CR_BUFFER_SMALL, CR_SUCCESS, RegDisposition_OpenExisting,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Registry::{
    HKEY, KEY_READ, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegQueryValueExW,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::core::{PCSTR, PCWSTR, s, w};

use super::vpl_sys::{
    FnClose, FnDecodeFrameAsync, FnDecodeHeader, FnEncodeFrameAsync, FnInitialize, FnQuery,
    FnQueryImpl, FnQueryVersion, FnSetFrameAllocator, FnSetHandle, FnSyncOperation, FnVideoParam,
};
use crate::RuntimeError;

/// The runtime's file name in its Driver Store folder.
pub const RUNTIME_FILE: &str = "libmfx64-gen.dll";
/// The display class, `GUID_DEVCLASS_DISPLAY`, as `StringFromGUID2` writes it.
const DISPLAY_CLASS: PCWSTR = w!("{4D36E968-E325-11CE-BFC1-08002BE10318}");
/// The value of the device's software key that names the runtime's folder.
const FOLDER_VALUE: PCWSTR = w!("DriverStorePathForVPL");
/// The longest folder read from the registry, in UTF-16 units (our own bound, far above a
/// Driver Store package folder).
const FOLDER_UNITS: usize = 1024;

/// The runtime's exports, every call of the backend goes through (module doc).
#[derive(Clone, Copy, Debug)]
pub struct Api {
    pub initialize: FnInitialize,
    pub close: FnClose,
    pub query_version: FnQueryVersion,
    pub set_handle: FnSetHandle,
    pub set_frame_allocator: FnSetFrameAllocator,
    pub sync_operation: FnSyncOperation,
    pub query: FnQuery,
    pub init: FnVideoParam,
    pub reset: FnVideoParam,
    pub close_encoder: FnClose,
    pub get_video_param: FnVideoParam,
    pub encode_frame_async: FnEncodeFrameAsync,
}

/// The decoder's exports and `MFXQueryIMPL` (module doc, The functions).
#[derive(Clone, Copy, Debug)]
pub struct DecodeApi {
    pub query_impl: FnQueryImpl,
    pub decode_header: FnDecodeHeader,
    pub query: FnQuery,
    pub init: FnVideoParam,
    pub reset: FnVideoParam,
    pub close: FnClose,
    pub decode_frame_async: FnDecodeFrameAsync,
}

/// The loaded runtime: its function table and the module that holds it. It must outlive every
/// session made through it.
pub struct VplLibrary {
    pub api: Api,
    /// `None` for the fake runtime of the tests.
    module: Option<Module>,
}

impl VplLibrary {
    /// Finds, vets and loads the runtime of the Intel adapter with PCI device id `device`
    /// (module doc).
    pub fn load(device: u32) -> Result<Self, RuntimeError> {
        let folder = driver_store_folder(device)?;
        let system = system_directory()?;
        let path = DriverStorePath::vetted(&folder, &system).ok_or_else(|| {
            missing(format!(
                "the driver names {folder:?} as the runtime's folder, which is not a package \
                 folder of {system}\\DriverStore\\FileRepository"
            ))
        })?;
        let module = Module::load(&path)?;
        let api = Api {
            initialize: module.proc(s!("MFXInitialize"), "MFXInitialize")?,
            close: module.proc(s!("MFXClose"), "MFXClose")?,
            query_version: module.proc(s!("MFXQueryVersion"), "MFXQueryVersion")?,
            set_handle: module.proc(s!("MFXVideoCORE_SetHandle"), "MFXVideoCORE_SetHandle")?,
            set_frame_allocator: module
                .proc(s!("MFXVideoCORE_SetFrameAllocator"), "MFXVideoCORE_SetFrameAllocator")?,
            sync_operation: module
                .proc(s!("MFXVideoCORE_SyncOperation"), "MFXVideoCORE_SyncOperation")?,
            query: module.proc(s!("MFXVideoENCODE_Query"), "MFXVideoENCODE_Query")?,
            init: module.proc(s!("MFXVideoENCODE_Init"), "MFXVideoENCODE_Init")?,
            reset: module.proc(s!("MFXVideoENCODE_Reset"), "MFXVideoENCODE_Reset")?,
            close_encoder: module.proc(s!("MFXVideoENCODE_Close"), "MFXVideoENCODE_Close")?,
            get_video_param: module
                .proc(s!("MFXVideoENCODE_GetVideoParam"), "MFXVideoENCODE_GetVideoParam")?,
            encode_frame_async: module
                .proc(s!("MFXVideoENCODE_EncodeFrameAsync"), "MFXVideoENCODE_EncodeFrameAsync")?,
        };
        tracing::info!("oneVPL runtime loaded from {}", path.display());
        Ok(Self { api, module: Some(module) })
    }

    /// The decoder's exports from the loaded module (module doc, The functions). A library
    /// without a module (the tests' fake) has none: `RuntimeError::Missing`.
    pub fn decoder(&self) -> Result<DecodeApi, RuntimeError> {
        let module = self
            .module
            .as_ref()
            .ok_or_else(|| missing(String::from("a library without a module has no decoder")))?;
        Ok(DecodeApi {
            query_impl: module.proc(s!("MFXQueryIMPL"), "MFXQueryIMPL")?,
            decode_header: module
                .proc(s!("MFXVideoDECODE_DecodeHeader"), "MFXVideoDECODE_DecodeHeader")?,
            query: module.proc(s!("MFXVideoDECODE_Query"), "MFXVideoDECODE_Query")?,
            init: module.proc(s!("MFXVideoDECODE_Init"), "MFXVideoDECODE_Init")?,
            reset: module.proc(s!("MFXVideoDECODE_Reset"), "MFXVideoDECODE_Reset")?,
            close: module.proc(s!("MFXVideoDECODE_Close"), "MFXVideoDECODE_Close")?,
            decode_frame_async: module
                .proc(s!("MFXVideoDECODE_DecodeFrameAsync"), "MFXVideoDECODE_DecodeFrameAsync")?,
        })
    }

    /// A library over `api` without a module: the tests' fake runtime.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fake(api: Api) -> Self {
        Self { api, module: None }
    }
}

/// A folder of the Driver Store and the runtime's full path in it, only made by
/// [`DriverStorePath::vetted`] (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriverStorePath {
    /// The runtime's full path, NUL-terminated UTF-16.
    library: Vec<u16>,
}

impl DriverStorePath {
    /// `folder` as a Driver Store path when it is an absolute drive path without `.` or `..`
    /// below `<system>\DriverStore\FileRepository\` (compared without ASCII case), with at least
    /// one folder after that; `None` for anything else (module doc). A trailing separator is
    /// allowed, a forward slash, an empty component, a NUL or a colon after the drive are not.
    pub fn vetted(folder: &str, system: &str) -> Option<Self> {
        let folder = folder.strip_suffix('\\').unwrap_or(folder);
        let system = system.strip_suffix('\\').unwrap_or(system);
        if !is_plain_drive_path(folder) || !is_plain_drive_path(system) {
            return None;
        }
        let root = format!("{system}\\DriverStore\\FileRepository\\");
        let below = folder.get(..root.len()).filter(|head| head.eq_ignore_ascii_case(&root))?;
        folder.get(below.len()..).filter(|package| !package.is_empty())?;
        let full = format!("{folder}\\{RUNTIME_FILE}");
        Some(Self { library: full.encode_utf16().chain(std::iter::once(0)).collect() })
    }

    /// The runtime's full path for the load.
    fn as_pcwstr(&self) -> PCWSTR {
        PCWSTR(self.library.as_ptr())
    }

    fn display(&self) -> String {
        let units = self.library.strip_suffix(&[0]).unwrap_or(&self.library);
        String::from_utf16_lossy(units)
    }
}

/// `X:\` followed by components of anything but a slash, a NUL or a colon, with no empty, `.` or
/// `..` component.
fn is_plain_drive_path(path: &str) -> bool {
    let mut chars = path.chars();
    let drive = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    let rest = path.get(2..).unwrap_or_default();
    drive
        && chars.next() == Some(':')
        && rest.starts_with('\\')
        && !rest.contains(['/', '\0', ':'])
        && rest
            .get(1..)
            .unwrap_or_default()
            .split('\\')
            .all(|part| !matches!(part, "" | "." | ".."))
}

/// Whether a device instance id names an Intel device (the dispatcher's test).
fn is_intel_instance(id: &str) -> bool {
    id.contains("VEN_8086") || id.contains("ven_8086")
}

/// The PCI device id after `DEV_` (or `dev_`) in a device instance id: the hex digits up to the
/// first other character, as `wcstoul` reads them; `None` without digits or for zero.
fn device_of_instance(id: &str) -> Option<u32> {
    let at = id.find("DEV_").or_else(|| id.find("dev_"))?;
    let digits = id.get(at + 4..)?;
    let end = digits.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(digits.len());
    u32::from_str_radix(digits.get(..end)?, 16).ok().filter(|&device| device != 0)
}

/// The folder `DriverStorePathForVPL` of the Intel adapter with PCI device id `device` names
/// (module doc, The lookup).
fn driver_store_folder(device: u32) -> Result<String, RuntimeError> {
    let flags = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
    let mut list = Vec::new();
    for _ in 0..4 {
        let mut units = 0_u32;
        // SAFETY: a valid out pointer and a constant NUL-terminated class filter.
        let sized = unsafe { CM_Get_Device_ID_List_SizeW(&raw mut units, DISPLAY_CLASS, flags) };
        if sized != CR_SUCCESS {
            return Err(missing(format!("cfgmgr32 listed no display devices ({})", sized.0)));
        }
        list = vec![0_u16; units as usize];
        // SAFETY: the buffer's length is passed with it; the filter is a constant.
        let listed = unsafe { CM_Get_Device_ID_ListW(DISPLAY_CLASS, &mut list, flags) };
        if listed == CR_SUCCESS {
            break;
        }
        if listed != CR_BUFFER_SMALL {
            return Err(missing(format!("cfgmgr32 listed no display devices ({})", listed.0)));
        }
    }
    for units in list.split(|&unit| unit == 0).filter(|id| !id.is_empty()) {
        let id = String::from_utf16_lossy(units);
        if !is_intel_instance(&id) || device_of_instance(&id) != Some(device) {
            continue;
        }
        if let Some(folder) = folder_of_instance(units) {
            return Ok(folder);
        }
    }
    Err(missing(format!(
        "no present Intel display device {device:#06x} names a oneVPL runtime \
         (DriverStorePathForVPL)"
    )))
}

/// The `DriverStorePathForVPL` value of one device instance's software key, or `None`.
fn folder_of_instance(id: &[u16]) -> Option<String> {
    let mut wide = id.to_vec();
    wide.push(0);
    let mut node = 0_u32;
    // SAFETY: a valid out pointer and a NUL-terminated instance id that outlives the call.
    let located = unsafe {
        CM_Locate_DevNodeW(&raw mut node, PCWSTR(wide.as_ptr()), CM_LOCATE_DEVNODE_NORMAL)
    };
    if located != CR_SUCCESS {
        return None;
    }
    let mut key = HKEY::default();
    // SAFETY: a located device node and a valid out pointer; the key is closed below.
    let opened = unsafe {
        CM_Open_DevNode_Key(
            node,
            KEY_READ.0,
            0,
            RegDisposition_OpenExisting,
            &raw mut key,
            CM_REGISTRY_SOFTWARE,
        )
    };
    if opened != CR_SUCCESS {
        return None;
    }
    let folder = read_folder(key);
    // SAFETY: the key was opened above and is closed once.
    let closed = unsafe { RegCloseKey(key) };
    // A key that does not close stays open until the process ends; the folder is read already.
    debug_assert_eq!(closed, ERROR_SUCCESS, "RegCloseKey of an open key");
    folder
}

/// The value `DriverStorePathForVPL` of `key` when it is a string of at most [`FOLDER_UNITS`].
fn read_folder(key: HKEY) -> Option<String> {
    let mut buffer = vec![0_u16; FOLDER_UNITS];
    let mut bytes = u32::try_from(buffer.len() * 2).unwrap_or(0);
    let mut kind = REG_VALUE_TYPE::default();
    // SAFETY: an open key, a constant value name, and out pointers to a buffer of `bytes` bytes,
    // the type and the size, all valid for the call.
    let read = unsafe {
        RegQueryValueExW(
            key,
            FOLDER_VALUE,
            None,
            Some(&raw mut kind),
            Some(buffer.as_mut_ptr().cast::<u8>()),
            Some(&raw mut bytes),
        )
    };
    if read != ERROR_SUCCESS || kind != REG_SZ {
        return None;
    }
    let units = buffer.get(..(bytes as usize) / 2)?;
    let text = units.split(|&unit| unit == 0).next().unwrap_or_default();
    Some(String::from_utf16_lossy(text))
}

/// The system directory (`C:\Windows\System32` on a standard install).
fn system_directory() -> Result<String, RuntimeError> {
    let mut buffer = [0_u16; 260];
    // SAFETY: the slice's length is passed with it.
    let written = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
    match buffer.get(..written) {
        Some(units) if written > 0 => Ok(String::from_utf16_lossy(units)),
        _ => Err(RuntimeError::Win32 {
            call: "GetSystemDirectoryW",
            detail: String::from("no system directory"),
        }),
    }
}

/// The module handle, freed on drop.
struct Module(HMODULE);

impl Module {
    fn load(path: &DriverStorePath) -> Result<Self, RuntimeError> {
        // SAFETY: a NUL-terminated full path that outlives the call; the flags search only the
        // DLL's own folder and System32 for its dependencies. The handle is owned by the
        // returned `Module` and freed once in `drop`.
        let handle = unsafe {
            LoadLibraryExW(
                DriverStorePath::as_pcwstr(path),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        }
        .map_err(|e| missing(format!("{} could not be loaded: {}", path.display(), e.message())))?;
        Ok(Self(handle))
    }

    /// The export `name` as the function type `F`, which must be the export's signature in
    /// the vendored headers (`super::vpl_sys`).
    fn proc<F: Copy>(&self, name: PCSTR, label: &'static str) -> Result<F, RuntimeError> {
        // SAFETY: `self.0` is the loaded DLL and `name` a constant NUL-terminated string.
        let proc = unsafe { GetProcAddress(self.0, name) }
            .ok_or(RuntimeError::EntryPointMissing { name: label })?;
        debug_assert_eq!(size_of::<F>(), size_of::<*const c_void>(), "a function pointer");
        // SAFETY: `F` is one of `vpl_sys`' `unsafe extern "C" fn` types, a pointer of the same
        // size as `proc`, and the header declares the export `name` with that signature.
        Ok(unsafe { std::mem::transmute_copy::<unsafe extern "system" fn() -> isize, F>(&proc) })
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

fn missing(detail: String) -> RuntimeError {
    RuntimeError::Missing { detail }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEM: &str = r"C:\Windows\System32";
    const PACKAGE: &str =
        r"C:\Windows\System32\DriverStore\FileRepository\iigd_dch.inf_amd64_0123456789abcdef";

    /// The vetted folder: what the one constructor accepts and what it refuses.
    #[test]
    fn only_a_package_folder_of_the_driver_store_vets() {
        let accepted = [
            PACKAGE,
            &format!("{PACKAGE}\\"),
            r"c:\windows\system32\driverstore\filerepository\iigd_dch.inf_amd64_x",
            r"C:\Windows\System32\DriverStore\FileRepository\pkg\sub",
        ];
        for folder in accepted {
            let path = DriverStorePath::vetted(folder, SYSTEM);
            let shown = path.as_ref().map(DriverStorePath::display);
            let expected = format!("{}\\libmfx64-gen.dll", folder.trim_end_matches('\\'));
            assert_eq!(shown, Some(expected), "{folder}");
        }
        let refused = [
            "",
            r"iigd_dch.inf_amd64_x",
            r"Windows\System32\DriverStore\FileRepository\pkg",
            r"\\server\share\Windows\System32\DriverStore\FileRepository\pkg",
            r"\\?\C:\Windows\System32\DriverStore\FileRepository\pkg",
            r"C:\Windows\System32\DriverStore\FileRepository\..\..\pkg",
            r"C:\Windows\System32\DriverStore\FileRepository\pkg\..\..\..\Temp",
            r"C:\Windows\System32\DriverStore\FileRepository\.\pkg",
            r"C:\Windows\System32\DriverStore\FileRepository\pkg\\x",
            r"C:\Windows\System32",
            r"C:\Windows\System32\DriverStore\FileRepository",
            r"C:\Windows\System32\DriverStore\FileRepository\",
            r"C:\Program Files\Backspin",
            r"C:\Windows\System32\DriverStore\FileRepositoryX\pkg",
            r"C:\Windows\System32\DriverStore\FileRepository.old\pkg",
            r"D:\Windows\System32\DriverStore\FileRepository\pkg",
            r"C:/Windows/System32/DriverStore/FileRepository/pkg",
            r"C:\Windows\System32\DriverStore\FileRepository\pkg:stream",
            "C:\\Windows\\System32\\DriverStore\\FileRepository\\pkg\0x",
        ];
        for folder in refused {
            assert_eq!(DriverStorePath::vetted(folder, SYSTEM), None, "{folder:?}");
        }
        // A system directory that is no plain drive path vets nothing.
        assert_eq!(DriverStorePath::vetted(PACKAGE, r"\\server\Windows\System32"), None);
        assert_eq!(DriverStorePath::vetted(PACKAGE, ""), None);
    }

    #[test]
    fn an_instance_id_names_its_vendor_and_device_as_the_dispatcher_reads_them() {
        let id = r"PCI\VEN_8086&DEV_A780&SUBSYS_88881043&REV_04\3&11583659&0&10";
        assert!(is_intel_instance(id));
        assert_eq!(device_of_instance(id), Some(0xa780));
        assert_eq!(device_of_instance(r"pci\ven_8086&dev_46a6&subsys_0"), Some(0x46a6));
        assert!(!is_intel_instance(r"PCI\VEN_10DE&DEV_2B85&SUBSYS_0"));
        assert_eq!(device_of_instance(r"PCI\VEN_8086"), None);
        assert_eq!(device_of_instance(r"PCI\VEN_8086&DEV_&SUBSYS_0"), None);
        assert_eq!(device_of_instance(r"PCI\VEN_8086&DEV_0000"), None);
    }

    /// On a machine without an Intel GPU the lookup finds no runtime for the device id of any
    /// adapter, also when the vendor is taken to be Intel's. The PCI device ids of the hardware
    /// adapters DXGI lists.
    fn adapter_device_ids() -> Vec<u32> {
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
        };
        // SAFETY: no arguments; the result is an owned factory.
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.unwrap();
        let mut devices = Vec::new();
        loop {
            let index = u32::try_from(devices.len()).unwrap();
            // SAFETY: a live factory; an index past the last adapter returns an error.
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
                break;
            };
            // SAFETY: a live adapter; the call fills a plain struct.
            let desc = unsafe { adapter.GetDesc1() }.unwrap();
            let software = desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0.cast_unsigned() != 0;
            devices.push(if software { 0 } else { desc.DeviceId });
        }
        devices.retain(|&device| device != 0);
        devices
    }

    #[test]
    fn the_lookup_answers_runtime_missing_for_the_adapters_here() {
        let devices = adapter_device_ids();
        assert!(!devices.is_empty(), "no hardware adapter");
        for device in devices {
            match VplLibrary::load(device) {
                Err(RuntimeError::Missing { detail }) => {
                    assert!(detail.contains("DriverStorePathForVPL"), "{detail}");
                }
                Err(other) => panic!("device {device:#06x}: {other}"),
                Ok(_) => panic!("device {device:#06x}: a oneVPL runtime on a machine without one"),
            }
        }
    }

    #[test]
    fn the_system_directory_is_a_plain_drive_path() {
        assert!(is_plain_drive_path(&system_directory().unwrap()));
    }
}
