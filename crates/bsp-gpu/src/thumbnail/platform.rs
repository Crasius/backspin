//! The D3D11 side of the thumbnail pass: the thumbnail-sized target the shader writes with its
//! view, the staging ring, and the read, which maps with `D3D11_MAP_FLAG_DO_NOT_WAIT` and calls the vtable directly, so "not done
//! yet" is an `HRESULT` compare instead of an error object, as the region masks' read does
//! (`crate::platform::masks`).
#![expect(unsafe_code, reason = "D3D11 texture and view creation, the copy and the staging map")]

use bsp_model::detect::{FrameView, PixelLayout};
use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_UNORDERED_ACCESS, D3D11_CPU_ACCESS_READ, D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
    ID3D11Texture2D, ID3D11UnorderedAccessView,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING;
use windows::core::Interface;

use crate::error::{CallContext, GpuError, created};
use crate::platform::GpuDevice;

/// The thumbnail of frames of one size as the shader writes it, and its staging textures.
pub(super) struct Target {
    texture: ID3D11Texture2D,
    view: [Option<ID3D11UnorderedAccessView>; 1],
    staging: Box<[ID3D11Texture2D]>,
    frame: FrameSize,
    thumbnail: FrameSize,
}

impl Target {
    /// The target of `thumbnail` pixels for `frame`-sized frames, with `slots` staging textures.
    /// Its format is R8G8B8A8, which a typed UAV writes on every D3D11 device; the shader stores
    /// (b, g, r, a) in it, so the bytes read back are BGRA (`shaders/thumbnail.hlsl`).
    pub(super) fn new(
        device: &GpuDevice,
        frame: FrameSize,
        thumbnail: FrameSize,
        slots: usize,
    ) -> Result<Self, GpuError> {
        let target = D3D11_TEXTURE2D_DESC {
            Width: thumbnail.width,
            Height: thumbnail.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_UNORDERED_ACCESS.0.cast_unsigned(),
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let texture = create_texture(device, &target, "CreateTexture2D(thumbnail)")?;
        let mut view = None;
        // SAFETY: a texture of this device with the UAV binding; without a desc the view covers
        // its one level in its own format.
        unsafe { device.device().CreateUnorderedAccessView(&texture, None, Some(&raw mut view)) }
            .context("CreateUnorderedAccessView(thumbnail)")?;
        let view = [Some(created("CreateUnorderedAccessView(thumbnail)", view)?)];
        let staging = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0.cast_unsigned(),
            ..target
        };
        let staging = (0..slots)
            .map(|_| create_texture(device, &staging, "CreateTexture2D(thumbnail staging)"))
            .collect::<Result<Box<[_]>, _>>()?;
        Ok(Self { texture, view, staging, frame, thumbnail })
    }

    /// The frame size the target is for.
    pub(super) fn frame(&self) -> FrameSize {
        self.frame
    }

    /// The thumbnail's size.
    pub(super) fn size(&self) -> FrameSize {
        self.thumbnail
    }

    /// The target as a dispatch binds it.
    pub(super) fn uav_slot(&self) -> &[Option<ID3D11UnorderedAccessView>; 1] {
        &self.view
    }

    /// Queues the copy of the thumbnail into staging slot `slot`.
    pub(super) fn copy_to_staging(&self, device: &GpuDevice, slot: usize) {
        let Some(staging) = self.staging.get(slot) else { return };
        // SAFETY: the staging texture has the target's size and format, and both live on this
        // device.
        unsafe { device.context().CopyResource(staging, &self.texture) };
    }

    /// Blocks until the copy into staging slot `slot` can be read (`crate::platform`'s `finish.rs`).
    #[cfg(test)]
    pub(super) fn finish(&self, device: &GpuDevice, slot: usize) {
        device.finish_copy(&self.staging[slot].cast().expect("a texture is a resource"));
    }

    /// Runs `read` on the thumbnail in staging slot `slot` if the GPU has finished its copy;
    /// `None` when it has not (never waits).
    pub(super) fn read<R>(
        &self,
        device: &GpuDevice,
        slot: usize,
        read: impl FnOnce(FrameView<'_>) -> R,
    ) -> Result<Option<R>, GpuError> {
        let Some(staging) = self.staging.get(slot) else { return Ok(None) };
        let context = device.context();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the vtable entry is Map of this valid context, called with a staging texture of
        // the same device, subresource 0, a CPU-readable map type and a valid out pointer.
        let status = unsafe {
            (context.vtable().Map)(
                context.as_raw(),
                staging.as_raw(),
                0,
                D3D11_MAP_READ,
                D3D11_MAP_FLAG_DO_NOT_WAIT.0.cast_unsigned(),
                &raw mut mapped,
            )
        };
        if status == DXGI_ERROR_WAS_STILL_DRAWING {
            return Ok(None);
        }
        status.ok().context("Map(thumbnail)")?;
        let stride = usize::try_from(mapped.RowPitch).unwrap_or(0);
        let row = usize::try_from(self.thumbnail.width).unwrap_or(usize::MAX).saturating_mul(4);
        let rows = usize::try_from(self.thumbnail.height).unwrap_or(0);
        let fits = !mapped.pData.is_null() && rows > 0 && stride >= row;
        let result = fits.then(|| {
            let len = stride * (rows - 1) + row;
            // SAFETY: a mapped staging texture holds `RowPitch` bytes for each of its `rows`
            // rows until the Unmap below; `len` ends inside the last row, and the slice does not
            // outlive `read`.
            let data = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), len) };
            read(FrameView {
                width: self.thumbnail.width,
                height: self.thumbnail.height,
                stride,
                layout: PixelLayout::Bgra8,
                data,
            })
        });
        // SAFETY: the texture was mapped above and its slice is gone.
        unsafe { context.Unmap(staging, 0) };
        result.map(Some).ok_or(GpuError::Missing("Map(thumbnail) rows"))
    }
}

fn create_texture(
    device: &GpuDevice,
    desc: &D3D11_TEXTURE2D_DESC,
    call: &'static str,
) -> Result<ID3D11Texture2D, GpuError> {
    let mut texture = None;
    // SAFETY: the desc is a valid borrow; no initial data; the out pointer is a valid local.
    unsafe { device.device().CreateTexture2D(desc, None, Some(&raw mut texture)) }.context(call)?;
    created(call, texture)
}
