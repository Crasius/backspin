//! Buffers a compute pass writes and the CPU reads: the raw UAV buffer the shader fills (the region
//! pass's class bits, a small picture's pixels), and the staging ring the CPU reads it from. The read
//! of a pipeline maps with `D3D11_MAP_FLAG_DO_NOT_WAIT` and calls
//! the vtable directly, so "not done yet" is an `HRESULT` compare instead of an error object:
//! the poll runs every frame and must not allocate or wait (PL-01, PL-03). [`MaskBuffers::wait`]
//! waits, for the stills of a worker thread.
//!
//! These buffers hold a few KB of bits; they are the only per-tick read-back (PL-06, DT-04).
#![expect(unsafe_code, reason = "D3D11 buffer creation, clears, copies and the staging map")]

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_UNORDERED_ACCESS, D3D11_BUFFER_DESC, D3D11_BUFFER_UAV, D3D11_BUFFER_UAV_FLAG_RAW,
    D3D11_CPU_ACCESS_READ, D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_REQ_RESOURCE_SIZE_IN_MEGABYTES_EXPRESSION_A_TERM,
    D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS, D3D11_UAV_DIMENSION_BUFFER,
    D3D11_UNORDERED_ACCESS_VIEW_DESC, D3D11_UNORDERED_ACCESS_VIEW_DESC_0, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, ID3D11Buffer, ID3D11UnorderedAccessView,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_TYPELESS;
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING;
use windows::core::Interface;

use super::device::GpuDevice;
use crate::error::{CallContext, GpuError, created};

/// 32-bit words per mask buffer at most: 128 MiB, the resource size every D3D11 device offers
/// (`D3D11_REQ_RESOURCE_SIZE_IN_MEGABYTES_EXPRESSION_A_TERM`; more only with enough video memory).
pub(crate) const MAX_WORDS: usize =
    D3D11_REQ_RESOURCE_SIZE_IN_MEGABYTES_EXPRESSION_A_TERM as usize * (1 << 20) / 4;

/// The output buffer of `words` 32-bit words and its staging copies.
pub(crate) struct MaskBuffers {
    output: ID3D11Buffer,
    uav: [Option<ID3D11UnorderedAccessView>; 1],
    staging: Box<[ID3D11Buffer]>,
    words: usize,
}

impl MaskBuffers {
    pub(crate) fn new(device: &GpuDevice, words: usize, slots: usize) -> Result<Self, GpuError> {
        // An empty layout still gets one word: D3D11 refuses zero-sized buffers.
        let elements = u32::try_from(words.max(1)).ok();
        let Some((elements, bytes)) = elements.and_then(|n| Some((n, n.checked_mul(4)?))) else {
            return Err(GpuError::InvalidRegions("mask buffer too large"));
        };
        let output = create_buffer(
            device,
            &D3D11_BUFFER_DESC {
                ByteWidth: bytes,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_UNORDERED_ACCESS.0.cast_unsigned(),
                CPUAccessFlags: 0,
                MiscFlags: D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS.0.cast_unsigned(),
                StructureByteStride: 0,
            },
        )?;
        let view = D3D11_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D11_UAV_DIMENSION_BUFFER,
            Anonymous: D3D11_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D11_BUFFER_UAV {
                    FirstElement: 0,
                    NumElements: elements,
                    Flags: D3D11_BUFFER_UAV_FLAG_RAW.0.cast_unsigned(),
                },
            },
        };
        let mut uav = None;
        // SAFETY: a raw-view buffer of this device; the desc views all its words as a raw buffer.
        unsafe {
            device.device().CreateUnorderedAccessView(
                &output,
                Some(&raw const view),
                Some(&raw mut uav),
            )
        }
        .context("CreateUnorderedAccessView(region masks)")?;
        let uav = created("CreateUnorderedAccessView(region masks)", uav)?;
        let staging_desc = D3D11_BUFFER_DESC {
            ByteWidth: bytes,
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0.cast_unsigned(),
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let staging = (0..slots)
            .map(|_| create_buffer(device, &staging_desc))
            .collect::<Result<Box<[ID3D11Buffer]>, GpuError>>()?;
        Ok(Self { output, uav: [Some(uav)], staging, words })
    }

    pub(crate) fn words(&self) -> usize {
        self.words
    }

    /// The staging copies.
    pub(crate) fn slots(&self) -> usize {
        self.staging.len()
    }

    pub(crate) fn uav_slot(&self) -> &[Option<ID3D11UnorderedAccessView>; 1] {
        &self.uav
    }

    /// Zeroes the output buffer before the shader ORs bits into it.
    pub(crate) fn clear(&self, device: &GpuDevice) {
        let [Some(uav)] = &self.uav else { return };
        // SAFETY: a raw buffer view of this device; raw views use the first value only.
        unsafe { device.context().ClearUnorderedAccessViewUint(uav, &[0; 4]) };
    }

    /// Queues the copy of the output into staging slot `slot`.
    pub(crate) fn copy_to_staging(&self, device: &GpuDevice, slot: usize) {
        let Some(staging) = self.staging.get(slot) else { return };
        // SAFETY: both buffers have the same size and live on this device.
        unsafe { device.context().CopyResource(staging, &self.output) };
    }

    /// Blocks until the copy into staging slot `slot` can be read (`finish.rs`).
    #[cfg(test)]
    pub(crate) fn finish(&self, device: &GpuDevice, slot: usize) {
        device.finish_copy(&self.staging[slot].cast().expect("a buffer is a resource"));
    }

    /// Runs `read` on the words of staging slot `slot` if the GPU has finished its copy; `None`
    /// when it has not (never waits).
    pub(crate) fn read<R>(
        &self,
        device: &GpuDevice,
        slot: usize,
        read: impl FnOnce(&[u32]) -> R,
    ) -> Result<Option<R>, GpuError> {
        self.map(device, slot, D3D11_MAP_FLAG_DO_NOT_WAIT.0.cast_unsigned(), read)
    }

    /// [`Self::read`] behind a wait for the card (`super::fence`): a driver may still need a moment
    /// for the copy then, which this takes.
    pub(crate) fn wait<R>(
        &self,
        device: &GpuDevice,
        slot: usize,
        read: impl FnOnce(&[u32]) -> R,
    ) -> Result<R, GpuError> {
        self.map(device, slot, 0, read)?.ok_or(GpuError::Missing("Map(small picture)"))
    }

    fn map<R>(
        &self,
        device: &GpuDevice,
        slot: usize,
        flags: u32,
        read: impl FnOnce(&[u32]) -> R,
    ) -> Result<Option<R>, GpuError> {
        let Some(staging) = self.staging.get(slot) else { return Ok(None) };
        let context = device.context();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the vtable entry is Map of this valid context, called with a staging buffer of
        // the same device, subresource 0, a CPU-readable map type and a valid out pointer.
        let status = unsafe {
            (context.vtable().Map)(
                context.as_raw(),
                staging.as_raw(),
                0,
                D3D11_MAP_READ,
                flags,
                &raw mut mapped,
            )
        };
        if status == DXGI_ERROR_WAS_STILL_DRAWING {
            return Ok(None);
        }
        status.ok().context("Map(region masks)")?;
        if mapped.pData.is_null() {
            return Err(GpuError::Missing("Map(region masks)"));
        }
        // SAFETY: a mapped staging buffer of `words` u32 values (at least 16-byte aligned), valid
        // until the Unmap below; the slice does not outlive `read`.
        let words = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u32>(), self.words) };
        let result = read(words);
        // SAFETY: the buffer was mapped above and its slice is gone.
        unsafe { context.Unmap(staging, 0) };
        Ok(Some(result))
    }
}

fn create_buffer(device: &GpuDevice, desc: &D3D11_BUFFER_DESC) -> Result<ID3D11Buffer, GpuError> {
    let mut buffer = None;
    // SAFETY: the desc is a valid borrow; no initial data; the out pointer is a valid local.
    unsafe { device.device().CreateBuffer(desc, None, Some(&raw mut buffer)) }
        .context("CreateBuffer(region masks)")?;
    created("CreateBuffer(region masks)", buffer)
}
