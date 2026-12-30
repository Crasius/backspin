//! The export's one step on the GPU's side that the recording path has no code for: a frame
//! from memory into an encoder input texture.
//!
//! The recorder's frames never leave the GPU (PL-06), so `bsp-gpu` has no upload. An export's
//! frames are read back from the GPU's decoder and blended in memory (`crate::export::picture::blend`), so
//! each one is written into one staging texture (`Map` for writing, the rows copied at the pitch the map
//! names, `Unmap`) and copied on the GPU into the pool texture the encoder reads
//! (`CopyResource`, which takes only textures of the same size: the pool's have rows below the
//! picture on some cards, `bsp_gpu::OutputTexture`, and so has the staging texture). The map waits
//! for the copy of the frame before; nothing else waits. An export is not a pipeline thread (PL-01): it runs in the worker process, beside the recorder.
#![expect(unsafe_code, reason = "D3D11 texture creation, the staging map and its row copies")]

use bsp_gpu::GpuDevice;
use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_WRITE, D3D11_MAP_WRITE, D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING, ID3D11Texture2D,
};

use crate::export::ExportError;
use crate::export::picture::blend::Nv12;

/// The staging texture an export's frames pass through (module doc).
pub(crate) struct Upload {
    staging: ID3D11Texture2D,
    width: usize,
    height: usize,
    /// The luma rows of the textures, at least the picture's; the chroma rows follow them.
    rows: usize,
}

fn failed(call: &'static str, error: &windows::core::Error) -> ExportError {
    ExportError::Gpu(format!("{call}: {error}"))
}

impl Upload {
    /// A staging texture on `device` for NV12 frames of `picture` that go into textures like
    /// `target`.
    pub(crate) fn new(
        device: &GpuDevice,
        picture: FrameSize,
        target: &ID3D11Texture2D,
    ) -> Result<Self, ExportError> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a valid texture; the call fills the local struct.
        unsafe { target.GetDesc(&raw mut desc) };
        if desc.Width != picture.width || desc.Height < picture.height {
            return Err(ExportError::Picture("the encoder's texture"));
        }
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_WRITE.0.cast_unsigned();
        desc.MiscFlags = 0;
        let mut staging = None;
        // SAFETY: the desc is a valid local; no initial data; the out pointer is a valid local.
        unsafe { device.device().CreateTexture2D(&raw const desc, None, Some(&raw mut staging)) }
            .map_err(|error| failed("CreateTexture2D(staging)", &error))?;
        let staging = staging
            .ok_or_else(|| ExportError::Gpu("CreateTexture2D(staging): no texture".into()))?;
        let (width, height) = (picture.width as usize, picture.height as usize);
        Ok(Self { staging, width, height, rows: desc.Height as usize })
    }

    /// Writes `picture` into `target`, an NV12 texture on `device` like the one of [`Self::new`].
    pub(crate) fn send(
        &self,
        device: &GpuDevice,
        picture: &Nv12,
        target: &ID3D11Texture2D,
    ) -> Result<(), ExportError> {
        let (width, height) = (self.width, self.height);
        if picture.width() != width || picture.height() != height {
            return Err(ExportError::Picture("its size"));
        }
        let context = device.context();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: a CPU-writable staging texture of this device, subresource 0, a valid out
        // pointer; flags 0 waits for the copy of the frame before.
        unsafe { context.Map(&self.staging, 0, D3D11_MAP_WRITE, 0, Some(&raw mut mapped)) }
            .map_err(|error| failed("Map(staging)", &error))?;
        let pitch = mapped.RowPitch as usize;
        let is_usable = !mapped.pData.is_null() && pitch >= width;
        if is_usable {
            // SAFETY: a mapped NV12 staging texture holds `rows` luma rows and `rows / 2` chroma
            // rows of `pitch` bytes each (the pitch is at least the width, checked above); the
            // mapping lives until the Unmap below and nothing else holds it.
            let bytes = unsafe {
                std::slice::from_raw_parts_mut(
                    mapped.pData.cast::<u8>(),
                    pitch * (self.rows + self.rows / 2),
                )
            };
            let (luma, chroma) = bytes.split_at_mut(pitch * self.rows);
            for (plane, source) in [(luma, picture.luma()), (chroma, picture.chroma())] {
                for (row, source) in plane.chunks_exact_mut(pitch).zip(source.chunks_exact(width)) {
                    if let Some(row) = row.get_mut(..width) {
                        row.copy_from_slice(source);
                    }
                }
            }
        }
        // SAFETY: the texture was mapped above and its slice is gone.
        unsafe { context.Unmap(&self.staging, 0) };
        if !is_usable {
            return Err(ExportError::Gpu("Map(staging): no rows".into()));
        }
        // SAFETY: both textures are NV12 of the same size on this device.
        unsafe { context.CopyResource(target, &self.staging) };
        Ok(())
    }
}
