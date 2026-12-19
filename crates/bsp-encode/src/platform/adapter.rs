//! The adapter a D3D11 device runs on, as the backend rule reads it: the PCI vendor and
//! device ids, the LUID and the adapter's index in DXGI's enumeration, from the device the engine
//! already made for the game (PL-06; `IDXGIDevice::GetAdapter`, `GetDesc`). Nothing here opens an
//! encoder.

use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_NOT_FOUND, IDXGIAdapter, IDXGIDevice, IDXGIFactory1,
};
use windows::core::Interface;

use crate::error::EncodeError;

/// NVIDIA's PCI vendor id.
pub(super) const NVIDIA: u32 = 0x10de;
/// AMD's PCI vendor id.
pub(super) const AMD: u32 = 0x1002;
/// Intel's PCI vendor id \[docs: the PCI-SIG vendor list\].
pub(super) const INTEL: u32 = 0x8086;

/// One adapter as the backend rule reads it (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Adapter {
    pub(super) vendor: u32,
    pub(super) device: u32,
    pub(super) luid: u64,
    /// The index in `IDXGIFactory1::EnumAdapters1`, which oneVPL's session names.
    pub(super) index: u32,
}

impl Adapter {
    /// The adapter of `device`.
    pub(super) fn of(device: &ID3D11Device) -> Result<Self, EncodeError> {
        let dxgi: IDXGIDevice =
            device.cast().map_err(|e| win32("QueryInterface(IDXGIDevice)", &e))?;
        // SAFETY: a live DXGI device; the call returns its adapter with a reference added.
        let adapter =
            unsafe { dxgi.GetAdapter() }.map_err(|e| win32("IDXGIDevice::GetAdapter", &e))?;
        // SAFETY: a live adapter; the call fills a plain struct.
        let desc = unsafe { adapter.GetDesc() }.map_err(|e| win32("IDXGIAdapter::GetDesc", &e))?;
        let luid = luid_of(desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart);
        Ok(Self {
            vendor: desc.VendorId,
            device: desc.DeviceId,
            luid,
            index: index_of(&adapter, luid)?,
        })
    }
}

/// The LUID as one number, high part shifted left by 32 (as `bsp_gpu` and the settings keep it).
fn luid_of(high: i32, low: u32) -> u64 {
    (u64::from(high.cast_unsigned()) << 32) | u64::from(low)
}

/// The index of the adapter with `luid` in its factory's enumeration.
fn index_of(adapter: &IDXGIAdapter, luid: u64) -> Result<u32, EncodeError> {
    // SAFETY: a live adapter; the call returns the factory that made it with a reference added.
    let factory: IDXGIFactory1 =
        unsafe { adapter.GetParent() }.map_err(|e| win32("IDXGIAdapter::GetParent", &e))?;
    for index in 0_u32.. {
        // SAFETY: a live factory; an index past the last adapter returns DXGI_ERROR_NOT_FOUND.
        let listed = match unsafe { factory.EnumAdapters1(index) } {
            Ok(listed) => listed,
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(error) => return Err(win32("IDXGIFactory1::EnumAdapters1", &error)),
        };
        // SAFETY: a live adapter; the call fills a plain struct.
        let desc =
            unsafe { listed.GetDesc1() }.map_err(|e| win32("IDXGIAdapter1::GetDesc1", &e))?;
        if luid_of(desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart) == luid {
            return Ok(index);
        }
    }
    Err(EncodeError::Win32 {
        call: "IDXGIFactory1::EnumAdapters1",
        detail: format!("no adapter with the device's LUID {luid:#x}"),
    })
}

fn win32(call: &'static str, error: &windows::core::Error) -> EncodeError {
    EncodeError::Win32 { call, detail: error.message() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_luid_is_one_number_with_the_high_part_on_top() {
        assert_eq!(luid_of(0, 0x1234), 0x1234);
        assert_eq!(luid_of(1, 0), 1 << 32);
        assert_eq!(luid_of(-1, u32::MAX), u64::MAX);
    }
}
