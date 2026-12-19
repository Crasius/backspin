//! Loading `amfrt64.dll`, the AMF runtime that ships with the AMD driver.
//!
//! - The DLL is loaded from System32 only (`LOAD_LIBRARY_SEARCH_SYSTEM32`), by its literal name,
//!   as NVENC's library is, so no copy in the working directory or on `PATH` can stand in for the
//!   driver's (repo-lint RL018 lists this file).
//! - `AMFQueryVersion` reports the runtime's version, which the log and every error of a refused
//!   property name; `AMFInit` with the vendored header's version hands out the runtime's one
//!   factory. There is no version floor of our own: \[measured\] the runtime 1.4.37.0 on a
//!   Radeon iGPU takes the header's 1.5.3, and a property a runtime does not know fails the
//!   open with that runtime's version named (`bsp-encode`'s setup). A runtime that refuses the
//!   header's version is `RuntimeError::TooOld`.
//! - The factory has no reference count; it lives as long as the module, which every object
//!   made from it must not outlive (the field order of the session).

use std::ptr::NonNull;

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{PCSTR, s, w};

use super::amf_sys::{AMF_FULL_VERSION, AMF_OK, Factory, FnInit, FnQueryVersion};
use super::status::named;
use crate::RuntimeError;

/// An AMF version as the runtime packs it: four 16-bit parts, major first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version(pub u64);

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let part = |shift: u32| (self.0 >> shift) & 0xffff;
        write!(f, "{}.{}.{}.{}", part(48), part(32), part(16), part(0))
    }
}

/// The loaded runtime: its factory and its version. It must outlive every object made from the
/// factory.
pub struct AmfLibrary {
    factory: NonNull<Factory>,
    pub version: Version,
    _module: Module,
}

impl AmfLibrary {
    pub fn load() -> Result<Self, RuntimeError> {
        let module = Module::load()?;
        let version = query_version(&module)?;
        let factory = init(&module, version)?;
        Ok(Self { factory, version, _module: module })
    }

    pub fn factory(&self) -> *mut Factory {
        self.factory.as_ptr()
    }
}

/// The module handle, freed on drop.
struct Module(HMODULE);

impl Module {
    fn load() -> Result<Self, RuntimeError> {
        // SAFETY: a constant, NUL-terminated file name; the flag limits the search to System32.
        // The handle is owned by the returned `Module` and freed once in `drop`.
        let handle =
            unsafe { LoadLibraryExW(w!("amfrt64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
                .map_err(|e| RuntimeError::Missing {
                    detail: format!(
                        "amfrt64.dll could not be loaded from System32 (no AMD driver?): {}",
                        e.message()
                    ),
                })?;
        Ok(Self(handle))
    }

    fn proc(
        &self,
        name: PCSTR,
        label: &'static str,
    ) -> Result<unsafe extern "system" fn() -> isize, RuntimeError> {
        // SAFETY: `self.0` is the loaded DLL and `name` a constant NUL-terminated string.
        let proc = unsafe { GetProcAddress(self.0, name) };
        proc.ok_or(RuntimeError::EntryPointMissing { name: label })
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

fn query_version(module: &Module) -> Result<Version, RuntimeError> {
    let name = "AMFQueryVersion";
    let proc = module.proc(s!("AMFQueryVersion"), name)?;
    // SAFETY: `core/Factory.h` declares this export as `AMF_RESULT AMF_CDECL_CALL
    // (amf_uint64*)`; cdecl is the `C` ABI, the same as `system` on x64.
    let query = unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, FnQueryVersion>(proc)
    };
    let mut version = 0_u64;
    // SAFETY: the pointer is a valid, aligned local the call fills.
    let status = unsafe { query(&raw mut version) };
    if status != AMF_OK {
        return Err(sessionless_error(name, status, "the runtime did not report its version"));
    }
    Ok(Version(version))
}

fn init(module: &Module, runtime: Version) -> Result<NonNull<Factory>, RuntimeError> {
    let proc = module.proc(s!("AMFInit"), "AMFInit")?;
    // SAFETY: `core/Factory.h` declares this export as `AMF_RESULT AMF_CDECL_CALL (amf_uint64,
    // AMFFactory**)`.
    let init = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, FnInit>(proc) };
    let mut factory: *mut Factory = std::ptr::null_mut();
    // SAFETY: the version is a plain number and the out pointer a valid local.
    let status = unsafe { init(AMF_FULL_VERSION, &raw mut factory) };
    let header = Version(AMF_FULL_VERSION);
    match NonNull::new(factory) {
        Some(factory) if status == AMF_OK => Ok(factory),
        _ => Err(RuntimeError::TooOld {
            detail: format!(
                "the AMD driver's AMF runtime {runtime} refused AMF {header} ({})",
                named(status)
            ),
        }),
    }
}

/// An error for a failed call made before a component exists.
fn sessionless_error(call: &'static str, status: i32, detail: &str) -> RuntimeError {
    RuntimeError::Call { call, status: named(status), detail: detail.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_prints_its_four_parts() {
        assert_eq!(Version(AMF_FULL_VERSION).to_string(), "1.5.3.0");
        assert_eq!(Version((1 << 48) | (4 << 32) | (37 << 16)).to_string(), "1.4.37.0");
    }
}
