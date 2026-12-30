//! The test device on the primary display's adapter and the staging read-back.

use bsp_model::detect::{FrameView, PixelLayout};
use windows::Win32::Foundation::{E_INVALIDARG, E_POINTER, HMODULE, POINT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1};
use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
use windows::core::{Error, Interface, Result};

/// A D3D11 device with BGRA support and multithread protection on the adapter that drives the
/// primary monitor; the default adapter when no adapter claims it.
pub fn display_device() -> Result<ID3D11Device> {
    let adapter = primary_adapter()?;
    let driver = if adapter.is_some() { D3D_DRIVER_TYPE_UNKNOWN } else { D3D_DRIVER_TYPE_HARDWARE };
    let mut device = None;
    // SAFETY: the out pointer is a valid local; the adapter is a live interface or none.
    unsafe {
        D3D11CreateDevice(
            adapter.as_ref(),
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            None,
        )
    }?;
    let device: ID3D11Device = device.ok_or_else(|| Error::from(E_POINTER))?;
    let multithread: ID3D11Multithread = device.cast()?;
    // SAFETY: a plain call on a live interface; it returns the previous setting.
    let _previous = unsafe { multithread.SetMultithreadProtected(true) };
    Ok(device)
}

/// The primary monitor, where the pattern window opens, as an `HMONITOR` integer.
pub fn primary_monitor() -> isize {
    primary_hmonitor().0 as isize
}

/// The primary monitor: the one lookup that decides where the pattern window opens, which adapter
/// [`display_device`] picks and what [`primary_monitor`] names.
pub(crate) fn primary_hmonitor() -> HMONITOR {
    // SAFETY: a plain query; MONITOR_DEFAULTTOPRIMARY always yields a monitor.
    unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }
}

fn primary_adapter() -> Result<Option<IDXGIAdapter>> {
    // SAFETY: a plain call.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }?;
    let primary = primary_hmonitor();
    for index in 0.. {
        // SAFETY: a plain call; past the last adapter it returns DXGI_ERROR_NOT_FOUND.
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else { break };
        for output_index in 0.. {
            // SAFETY: as above, for the adapter's outputs.
            let Ok(output) = (unsafe { adapter.EnumOutputs(output_index) }) else { break };
            // SAFETY: a plain call on a live output.
            let desc = unsafe { output.GetDesc() }?;
            if desc.Monitor == primary {
                return adapter.cast().map(Some);
            }
        }
    }
    Ok(None)
}

/// Copies captured BGRA8 textures into a staging texture and maps them, for tests only.
pub struct Readback {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    staging: Option<(ID3D11Texture2D, u32, u32)>,
}

impl Readback {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        // SAFETY: a plain call on a live device.
        let context = unsafe { device.GetImmediateContext() }?;
        Ok(Self { device: device.clone(), context, staging: None })
    }

    /// Hands `read` the top-left `width x height` pixels of `texture`, which must be BGRA8.
    pub fn read<R>(
        &mut self,
        texture: &ID3D11Texture2D,
        width: u32,
        height: u32,
        read: impl FnOnce(FrameView<'_>) -> R,
    ) -> Result<R> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `desc` is a valid local the call fills.
        unsafe { texture.GetDesc(&raw mut desc) };
        let fits = width > 0 && height > 0 && width <= desc.Width && height <= desc.Height;
        if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM || !fits {
            return Err(Error::new(E_INVALIDARG, "read-back takes BGRA8 within the texture"));
        }
        let staging = self.staging_for(width, height)?;
        let region = D3D11_BOX { left: 0, top: 0, front: 0, right: width, bottom: height, back: 1 };
        // SAFETY: both textures are live, of one format; the box lies inside both.
        unsafe {
            self.context.CopySubresourceRegion(
                &staging,
                0,
                0,
                0,
                0,
                texture,
                0,
                Some(&raw const region),
            );
        };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the staging texture has CPU read access; `mapped` is a valid local.
        unsafe { self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped)) }?;
        let stride = usize::try_from(mapped.RowPitch).unwrap_or(0);
        let rows = usize::try_from(height).unwrap_or(0);
        let len = stride * (rows - 1) + usize::try_from(width).unwrap_or(0) * 4;
        // SAFETY: while mapped, `pData` points at `RowPitch * height` readable bytes; `len` stays
        // within them, and the slice dies before the Unmap below.
        let data = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), len) };
        let result = read(FrameView { width, height, stride, layout: PixelLayout::Bgra8, data });
        // SAFETY: the texture was mapped above and the slice is gone.
        unsafe { self.context.Unmap(&staging, 0) };
        Ok(result)
    }

    fn staging_for(&mut self, width: u32, height: u32) -> Result<ID3D11Texture2D> {
        if let Some((texture, w, h)) = &self.staging
            && (*w, *h) == (width, height)
        {
            return Ok(texture.clone());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0.cast_unsigned(),
            MiscFlags: 0,
        };
        let mut texture = None;
        // SAFETY: `desc` describes a valid staging texture; the out pointer is a valid local.
        unsafe { self.device.CreateTexture2D(&raw const desc, None, Some(&raw mut texture)) }?;
        let texture = texture.ok_or_else(|| Error::from(E_POINTER))?;
        self.staging = Some((texture.clone(), width, height));
        Ok(texture)
    }
}

/// The size of `texture` as (width, height), of which a captured picture may be a part.
pub fn texture_size(texture: &ID3D11Texture2D) -> (u32, u32) {
    let mut described = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: a plain call on a live texture; `described` is a valid local.
    unsafe { texture.GetDesc(&raw mut described) };
    (described.Width, described.Height)
}
