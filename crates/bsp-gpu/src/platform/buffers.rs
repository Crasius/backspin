//! Raw buffers a compute shader reads (`ByteAddressBuffer`): numbers and pixels the CPU made, copied
//! into the card's memory once and read there for as many frames as they hold. Into one that is made
//! for it ([`RawBuffer::to_draw_into`]) a pass writes too.
#![expect(unsafe_code, reason = "D3D11 buffer and view creation, the update and the copy")]

use windows::Win32::Graphics::Direct3D::D3D11_SRV_DIMENSION_BUFFEREX;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_UNORDERED_ACCESS, D3D11_BOX, D3D11_BUFFER_DESC,
    D3D11_BUFFER_UAV, D3D11_BUFFER_UAV_FLAG_RAW, D3D11_BUFFEREX_SRV, D3D11_BUFFEREX_SRV_FLAG_RAW,
    D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS, D3D11_SHADER_RESOURCE_VIEW_DESC,
    D3D11_SHADER_RESOURCE_VIEW_DESC_0, D3D11_UAV_DIMENSION_BUFFER,
    D3D11_UNORDERED_ACCESS_VIEW_DESC, D3D11_UNORDERED_ACCESS_VIEW_DESC_0, D3D11_USAGE_DEFAULT,
    ID3D11Buffer, ID3D11ShaderResourceView, ID3D11UnorderedAccessView,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_TYPELESS;

use super::device::GpuDevice;
use crate::error::{CallContext, GpuError, created};

/// A raw buffer of whole 32-bit words (module doc).
pub(crate) struct RawBuffer {
    buffer: ID3D11Buffer,
    view: ID3D11ShaderResourceView,
    /// For a pass that writes.
    uav: Option<[Option<ID3D11UnorderedAccessView>; 1]>,
    bytes: u32,
}

impl RawBuffer {
    /// `bytes` of memory, at least a word and rounded up to one; what stands in it is undefined.
    pub(crate) fn new(device: &GpuDevice, bytes: u32) -> Result<Self, GpuError> {
        Self::bound(device, bytes, D3D11_BIND_SHADER_RESOURCE.0)
    }

    /// The same for a pass to write into.
    pub(crate) fn to_draw_into(device: &GpuDevice, bytes: u32) -> Result<Self, GpuError> {
        let bind = D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_UNORDERED_ACCESS.0;
        let mut own = Self::bound(device, bytes, bind)?;
        let desc = D3D11_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D11_UAV_DIMENSION_BUFFER,
            Anonymous: D3D11_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D11_BUFFER_UAV {
                    FirstElement: 0,
                    NumElements: own.bytes / 4,
                    Flags: D3D11_BUFFER_UAV_FLAG_RAW.0.cast_unsigned(),
                },
            },
        };
        let mut uav = None;
        // SAFETY: a raw-view buffer of this device bound for it; the desc views all its words.
        unsafe {
            device.device().CreateUnorderedAccessView(
                &own.buffer,
                Some(&raw const desc),
                Some(&raw mut uav),
            )
        }
        .context("CreateUnorderedAccessView(raw)")?;
        own.uav = Some([Some(created("CreateUnorderedAccessView(raw)", uav)?)]);
        Ok(own)
    }

    fn bound(device: &GpuDevice, bytes: u32, bind: i32) -> Result<Self, GpuError> {
        let too_large = GpuError::Unsupported("a buffer of more than 4 GB");
        let bytes = bytes.max(4).checked_next_multiple_of(4).ok_or(too_large)?;
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: bytes,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: bind.cast_unsigned(),
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS.0.cast_unsigned(),
            StructureByteStride: 0,
        };
        let mut buffer = None;
        // SAFETY: the desc is a valid local; no initial data; the out pointer is a valid local.
        unsafe { device.device().CreateBuffer(&raw const desc, None, Some(&raw mut buffer)) }
            .context("CreateBuffer(raw)")?;
        let buffer = created("CreateBuffer(raw)", buffer)?;
        let desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D11_SRV_DIMENSION_BUFFEREX,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                BufferEx: D3D11_BUFFEREX_SRV {
                    FirstElement: 0,
                    NumElements: bytes / 4,
                    Flags: D3D11_BUFFEREX_SRV_FLAG_RAW.0.cast_unsigned(),
                },
            },
        };
        let mut view = None;
        // SAFETY: a raw-view buffer of this device; the desc views all its words.
        unsafe {
            device.device().CreateShaderResourceView(
                &buffer,
                Some(&raw const desc),
                Some(&raw mut view),
            )
        }
        .context("CreateShaderResourceView(raw)")?;
        let view = created("CreateShaderResourceView(raw)", view)?;
        Ok(Self { buffer, view, uav: None, bytes })
    }

    pub(crate) fn bytes(&self) -> u32 {
        self.bytes
    }

    pub(crate) fn view(&self) -> &ID3D11ShaderResourceView {
        &self.view
    }

    /// The view a pass writes through; `None` for a buffer that is only read.
    pub(crate) const fn uav_slot(&self) -> Option<&[Option<ID3D11UnorderedAccessView>; 1]> {
        self.uav.as_ref()
    }

    /// Writes `data`, whole words, at byte `at`; queued before the next dispatch. `false` when it
    /// does not fit, which writes nothing.
    pub(crate) fn write(&self, device: &GpuDevice, at: u32, data: &[u8]) -> bool {
        let end = u32::try_from(data.len()).ok().and_then(|length| at.checked_add(length));
        let Some(end) = end.filter(|end| *end <= self.bytes) else { return false };
        if data.is_empty() {
            return true;
        }
        let region = D3D11_BOX { left: at, top: 0, front: 0, right: end, bottom: 1, back: 1 };
        // SAFETY: the region lies inside the buffer (checked above) and `data` holds its bytes; the
        // call copies them before it returns.
        unsafe {
            device.context().UpdateSubresource(
                &self.buffer,
                0,
                Some(&raw const region),
                data.as_ptr().cast(),
                0,
                0,
            );
        };
        true
    }

    /// Copies `length` bytes of `from` at byte `source` to byte `at` of this buffer, on the card.
    /// `false` when either range does not fit, which copies nothing.
    pub(crate) fn copy(
        &self,
        device: &GpuDevice,
        at: u32,
        (from, source, length): (&Self, u32, u32),
    ) -> bool {
        let end = source.checked_add(length).filter(|end| *end <= from.bytes);
        let fits = at.checked_add(length).is_some_and(|end| end <= self.bytes);
        let Some(end) = end.filter(|_| fits) else { return false };
        let region = D3D11_BOX { left: source, top: 0, front: 0, right: end, bottom: 1, back: 1 };
        // SAFETY: two buffers of this device; both ranges lie inside them (checked above).
        unsafe {
            device.context().CopySubresourceRegion(
                &self.buffer,
                0,
                at,
                0,
                0,
                &from.buffer,
                0,
                Some(&raw const region),
            );
        };
        true
    }
}
