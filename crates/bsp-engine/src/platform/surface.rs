//! A texture holding a test's pixels, the stand-in for a WGC frame surface in the detector's and
//! the capture sink's GPU tests: the test copies it into a capture lease the way the WGC callback
//! copies a frame (`CaptureTexture::copy_from_surface`). Tests only; shipped frames come from WGC.
#![expect(unsafe_code, reason = "D3D11 texture creation with initial data and a blocking map")]

use bsp_gpu::GpuDevice;
use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
};

/// A texture of `size` holding `bgra`, tightly packed rows of four bytes per pixel, in the format
/// and binding of a WGC frame surface.
pub(crate) fn bgra_surface(device: &GpuDevice, size: FrameSize, bgra: &[u8]) -> ID3D11Texture2D {
    let rows = usize::try_from(size.height).unwrap();
    let pitch = size.width * 4;
    assert_eq!(bgra.len(), usize::try_from(pitch).unwrap() * rows, "one BGRA8 frame of {size}");
    surface(device, size, DXGI_FORMAT_B8G8R8A8_UNORM, bgra)
}

/// An FP16 texture of `size` of zeros (black, transparent), in the format and binding of a WGC
/// frame surface on an HDR display.
pub(crate) fn scrgb_surface(device: &GpuDevice, size: FrameSize) -> ID3D11Texture2D {
    let bytes = vec![0_u8; usize::try_from(size.width * size.height * 8).unwrap()];
    surface(device, size, DXGI_FORMAT_R16G16B16A16_FLOAT, &bytes)
}

/// Blocks until the GPU finished everything submitted to `device`'s context so far: it copies a
/// pixel into a staging texture and maps it, which returns once that copy, the last command, ran.
pub(crate) fn await_gpu(device: &GpuDevice) {
    let pixel = bgra_surface(device, FrameSize::new(1, 1), &[0; 4]);
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: the out pointer is a valid local.
    unsafe { pixel.GetDesc(&raw mut desc) };
    desc.Usage = D3D11_USAGE_STAGING;
    desc.BindFlags = 0;
    desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0.cast_unsigned();
    let mut staging = None;
    // SAFETY: the desc is a valid local; no initial data; the out pointer is a valid local.
    unsafe { device.device().CreateTexture2D(&raw const desc, None, Some(&raw mut staging)) }
        .expect("CreateTexture2D of the staging pixel");
    let staging: ID3D11Texture2D = staging.expect("CreateTexture2D returns its texture");
    let context = device.context();
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: both textures are one BGRA8 pixel on this device.
    unsafe { context.CopyResource(&staging, &pixel) };
    // SAFETY: a CPU-readable staging texture of this device, subresource 0, a valid out pointer;
    // flags 0 makes the map wait for the copy.
    unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped)) }
        .expect("Map of the staging pixel");
    // SAFETY: the texture was mapped above; nothing holds its data.
    unsafe { context.Unmap(&staging, 0) };
}

/// A texture of `size` and `format` holding `bytes`, tightly packed rows.
fn surface(
    device: &GpuDevice,
    size: FrameSize,
    format: DXGI_FORMAT,
    bytes: &[u8],
) -> ID3D11Texture2D {
    let rows = usize::try_from(size.height).unwrap();
    let pitch = u32::try_from(bytes.len() / rows).unwrap();
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.width,
        Height: size.height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0.cast_unsigned(),
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let data = D3D11_SUBRESOURCE_DATA {
        pSysMem: bytes.as_ptr().cast(),
        SysMemPitch: pitch,
        SysMemSlicePitch: 0,
    };
    let mut texture = None;
    // SAFETY: the desc and the data are valid locals; the data points at `height` rows of `pitch`
    // bytes (the callers check the length), which D3D11 copies before the call returns; the out pointer is a
    // valid local.
    unsafe {
        device.device().CreateTexture2D(
            &raw const desc,
            Some(&raw const data),
            Some(&raw mut texture),
        )
    }
    .expect("CreateTexture2D of the test surface");
    texture.expect("CreateTexture2D returns its texture")
}
