//! A oneVPL session on the adapter, hardware only (module doc of `super`, Hardware only).
//!
//! - **The adapter** is the one the process decodes on, found again by its LUID: its PCI device
//!   id names the runtime's Driver Store folder, its index in `EnumAdapters1` the session's
//!   `VendorImplID` (the dispatcher's low-latency rule, as bsp-encode's encoder).
//! - **The session**: `MFXInitialize` with D3D11 acceleration; a refusal is
//!   `Runtime(Init(status))`. Then `MFXQueryIMPL`: anything but a hardware base type (the
//!   software implementation above all) closes the session and is `Runtime(Missing)`.
//!   [`Runtime`] closes the decoder (once one was made) and the session on drop.

use bsp_gpu::{Adapter, AdapterChoice};
use bsp_sdk::RuntimeError;
use bsp_sdk::vpl::library::{Api, DecodeApi, VplLibrary};
use bsp_sdk::vpl::status::named;
use bsp_sdk::vpl::vpl_sys::{
    Impl, InitializationParam, MFX_ACCEL_MODE_VIA_D3D11, MFX_ERR_NONE, MFX_IMPL_HARDWARE,
    MFX_IMPL_HARDWARE_ANY, MFX_IMPL_HARDWARE2, MFX_IMPL_HARDWARE3, MFX_IMPL_HARDWARE4, Session,
    Status, impl_base_type,
};
use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_NOT_FOUND, IDXGIFactory1};

use crate::error::{DecodeError, RuntimeState};
use crate::gpu::{Backend, Gpu};

/// The adapter as the runtime and the session name it (module doc, The adapter).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AdapterIds {
    /// The PCI device id.
    pub device: u32,
    /// The index in `IDXGIFactory1::EnumAdapters1`.
    pub index: u32,
}

/// The ids of `gpu`'s adapter (module doc, The adapter).
pub(super) fn adapter_of(gpu: &Gpu) -> Result<AdapterIds, DecodeError> {
    let adapter = Adapter::find(AdapterChoice::Luid(gpu.luid())).map_err(|error| {
        tracing::warn!(%error, gpu = gpu.name(), "decode: the adapter went away");
        DecodeError::NoAdapter
    })?;
    let dxgi = adapter.dxgi();
    // SAFETY: a live adapter; the call fills a plain struct.
    let desc = unsafe { dxgi.GetDesc1() }.map_err(|e| win32("IDXGIAdapter1::GetDesc1", &e))?;
    // SAFETY: a live adapter; the call returns the factory that made it with a reference added.
    let factory: IDXGIFactory1 =
        unsafe { dxgi.GetParent() }.map_err(|e| win32("IDXGIAdapter1::GetParent", &e))?;
    for index in 0_u32.. {
        // SAFETY: a live factory; an index past the last adapter returns DXGI_ERROR_NOT_FOUND.
        let listed = match unsafe { factory.EnumAdapters1(index) } {
            Ok(listed) => listed,
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(error) => return Err(win32("IDXGIFactory1::EnumAdapters1", &error)),
        };
        // SAFETY: a live adapter; the call fills a plain struct.
        let other =
            unsafe { listed.GetDesc1() }.map_err(|e| win32("IDXGIAdapter1::GetDesc1", &e))?;
        if other.AdapterLuid.HighPart == desc.AdapterLuid.HighPart
            && other.AdapterLuid.LowPart == desc.AdapterLuid.LowPart
        {
            return Ok(AdapterIds { device: desc.DeviceId, index });
        }
    }
    tracing::warn!(gpu = gpu.name(), "decode: the adapter is not in DXGI's list");
    Err(DecodeError::NoAdapter)
}

fn win32(call: &'static str, error: &windows::core::Error) -> DecodeError {
    DecodeError::Failed { backend: Backend::Vpl, call, code: i64::from(error.code().0) }
}

/// A runtime that did not load as the seam's error.
pub(super) fn load_error(error: &RuntimeError) -> DecodeError {
    match *error {
        RuntimeError::Missing { .. } => DecodeError::Runtime(RuntimeState::Missing),
        RuntimeError::EntryPointMissing { name } => {
            DecodeError::Runtime(RuntimeState::TooOld(name))
        }
        RuntimeError::TooOld { .. } => DecodeError::Runtime(RuntimeState::TooOld("MFXInitialize")),
        RuntimeError::Call { call, status, .. } => {
            DecodeError::Failed { backend: Backend::Vpl, call, code: status.code }
        }
        RuntimeError::Win32 { call, .. } => {
            DecodeError::Failed { backend: Backend::Vpl, call, code: 0 }
        }
    }
}

/// A failed runtime call as the seam's error, logged with the status's name.
pub(super) fn failed(call: &'static str, status: Status) -> DecodeError {
    tracing::warn!(call, status = %named(status), "decode: a oneVPL call failed");
    DecodeError::Failed { backend: Backend::Vpl, call, code: i64::from(status) }
}

/// Whether `implementation` (`mfxIMPL`) runs on the GPU: its base type is one of the hardware
/// ones, never the software implementation, `AUTO` or anything newer than the header.
pub(super) const fn is_hardware(implementation: Impl) -> bool {
    matches!(
        impl_base_type(implementation),
        MFX_IMPL_HARDWARE
            | MFX_IMPL_HARDWARE_ANY
            | MFX_IMPL_HARDWARE2
            | MFX_IMPL_HARDWARE3
            | MFX_IMPL_HARDWARE4
    )
}

/// A oneVPL session on the GPU, closed on drop (module doc, The session).
pub(super) struct Runtime {
    session: Session,
    decode: DecodeApi,
    /// `MFXVideoDECODE_Init` succeeded, so drop closes the decoder first.
    decoding: bool,
    library: VplLibrary,
}

impl Runtime {
    /// Opens a session on the adapter with DXGI index `index` and checks that it is hardware
    /// (module doc, The session).
    pub(super) fn start(
        library: VplLibrary,
        decode: DecodeApi,
        index: u32,
    ) -> Result<Self, DecodeError> {
        let param = InitializationParam {
            acceleration_mode: MFX_ACCEL_MODE_VIA_D3D11,
            reserved: [0; 3],
            num_ext_param: 0,
            ext_param: std::ptr::null_mut(),
            vendor_impl_id: index,
            reserved2: [0; 3],
        };
        let mut session: Session = std::ptr::null_mut();
        // SAFETY: the parameter is a plain value and the out pointer a valid local.
        let status = unsafe { (library.api.initialize)(param, &raw mut session) };
        if status != MFX_ERR_NONE || session.is_null() {
            tracing::warn!(status = %named(status), "decode: the oneVPL runtime did not start");
            return Err(DecodeError::Runtime(RuntimeState::Init(i64::from(status))));
        }
        let runtime = Self { session, decode, decoding: false, library };
        let mut implementation: Impl = 0;
        // SAFETY: a live session and a valid out pointer.
        let status =
            unsafe { (runtime.decode.query_impl)(runtime.session, &raw mut implementation) };
        if status != MFX_ERR_NONE {
            return Err(failed("MFXQueryIMPL", status));
        }
        if !is_hardware(implementation) {
            tracing::warn!(
                implementation = format_args!("{implementation:#06x}"),
                "decode: the oneVPL session is no hardware implementation; refused"
            );
            return Err(DecodeError::Runtime(RuntimeState::Missing));
        }
        Ok(runtime)
    }

    pub(super) fn api(&self) -> &Api {
        &self.library.api
    }

    pub(super) fn decode(&self) -> &DecodeApi {
        &self.decode
    }

    pub(super) fn session(&self) -> Session {
        self.session
    }

    /// The decoder was made: drop closes it.
    pub(super) fn set_decoding(&mut self) {
        self.decoding = true;
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if self.decoding {
            // SAFETY: the decoder of this live session was initialised and is closed only here.
            let status = unsafe { (self.decode.close)(self.session) };
            if status != MFX_ERR_NONE {
                tracing::warn!(status = %named(status), "MFXVideoDECODE_Close failed");
            }
        }
        // SAFETY: the session was initialised and is closed only here.
        let status = unsafe { (self.library.api.close)(self.session) };
        if status != MFX_ERR_NONE {
            tracing::warn!(status = %named(status), "MFXClose failed");
        }
    }
}
