//! Which card a display hangs on ([`card_of_display`]), and the device of a PC that has none
//! ([`software_device`]): what the app's window draws with.
//!
//! The window draws on the card its display hangs on, whatever card records, so the desktop takes its
//! pictures without a copy between cards. The recorder never asks here: it follows the settings
//! (`super::device`).
#![expect(unsafe_code, reason = "DXGI calls to find the card of a display")]

use std::sync::Arc;

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct3D11::D3D11_CREATE_DEVICE_BGRA_SUPPORT;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_NOT_FOUND, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory4,
};
use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
use windows::core::Interface as _;

use super::device::{Adapter, GpuDevice, hardware_adapters};
use crate::error::{CallContext as _, GpuError};

/// The LUID of the card `display` (an `HMONITOR`) hangs on; none for the display Windows starts on.
/// Where no card has it, as in a remote session, the first card there is.
///
/// # Errors
///
/// The PC has no graphics card, or DXGI failed.
pub fn card_of_display(display: Option<isize>) -> Result<u64, GpuError> {
    let display = display.map_or_else(first_display, |display| HMONITOR(display as *mut _));
    let cards = hardware_adapters(&factory()?)?;
    for (dxgi, info) in &cards {
        if shows(dxgi, display)? {
            return Ok(info.luid);
        }
    }
    cards.first().map(|(_, info)| info.luid).ok_or(GpuError::NoCard)
}

/// A device on Windows' software renderer (WARP), for a window without a card to draw it. It decodes
/// and records nothing.
///
/// # Errors
///
/// Windows has no such renderer here, or the device could not be made.
pub fn software_device() -> Result<Arc<GpuDevice>, GpuError> {
    let factory: IDXGIFactory4 = factory()?.cast().context("QueryInterface(IDXGIFactory4)")?;
    // SAFETY: a valid factory.
    let dxgi = unsafe { factory.EnumWarpAdapter() }.context("IDXGIFactory4::EnumWarpAdapter")?;
    // Several threads draw: only a driver's own threads are in the way (`GpuDevice::shared`).
    let device = GpuDevice::open(&Adapter::of(dxgi)?, D3D11_CREATE_DEVICE_BGRA_SUPPORT)?;
    Ok(Arc::new(device))
}

fn factory() -> Result<IDXGIFactory1, GpuError> {
    // SAFETY: no preconditions; the factory is released when it drops.
    unsafe { CreateDXGIFactory1() }.context("CreateDXGIFactory1")
}

fn first_display() -> HMONITOR {
    // SAFETY: a plain point; the flag gives the first display when none has it.
    unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) }
}

/// Whether `display` hangs on `adapter`.
fn shows(adapter: &IDXGIAdapter1, display: HMONITOR) -> Result<bool, GpuError> {
    for index in 0_u32.. {
        // SAFETY: a valid adapter; an index past its last output returns DXGI_ERROR_NOT_FOUND.
        let output = match unsafe { adapter.EnumOutputs(index) } {
            Ok(output) => output,
            Err(end) if end.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(source) => {
                return Err(GpuError::Call { call: "IDXGIAdapter::EnumOutputs", source });
            }
        };
        // SAFETY: a valid output; the call fills a plain struct.
        let desc = unsafe { output.GetDesc() }.context("IDXGIOutput::GetDesc")?;
        if desc.Monitor == display {
            return Ok(true);
        }
    }
    Ok(false)
}
