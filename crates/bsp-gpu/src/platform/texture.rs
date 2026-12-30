//! The texture kinds the passes work on and their views.
//!
//! - [`CaptureTexture`]: a WGC surface, BGRA8 (SDR) or FP16 scRGB (HDR), read where it is through
//!   a shader resource view, which WGC's surfaces allow \[measured\]: a copy is a second render
//!   packet a frame on the engine the game draws with (`bsp-engine`, `frame::capture`). No
//!   document promises that a surface may be read so, and one that may not is read from a copy in a
//!   texture of our own ([`CaptureTexture::to_copy_into`]).
//! - [`OutputTexture`]: the conversion's output and NVENC's input. `D3D11_USAGE_DEFAULT`, no CPU
//!   access, bound as render target (as NVIDIA's own D3D11 encoder sample creates its inputs; the
//!   NVENC guide names no bind flag for D3D11 inputs) and as unordered access for the compute
//!   shader. NV12 (4:2:0): the shader writes the luma plane through an `R8_UNORM` view and the
//!   chroma plane through an `R8G8_UNORM` view (`CreateUnorderedAccessView1` with a plane slice,
//!   D3D11.3). AYUV (4:4:4): one packed plane written through an `R8G8B8A8_UNORM` view,
//!   whose channels are the format's bytes in order: R is Cr (V), G is Cb (U), B is luma, A alpha
//!   \[docs: `DXGI_FORMAT_AYUV`, "Valid view formats"\]. On an NVIDIA card it has rows below the
//!   picture up to a multiple of [`NVENC_ROWS`], which nobody writes or reads: without them the
//!   driver spends a pass of the graphics engine a frame on an AV1 encode of some heights, 1440
//!   and 720 among them (`bsp_encode`, `platform::nvenc::inputs`, Rows). An encoder that refuses
//!   such a texture gets one of exactly its picture's size ([`GpuDevice::refuse_spare_rows`]), as
//!   the encoders of the other vendors do.
//! - [`Halfway`]: what one pass leaves for the next.
#![expect(unsafe_code, reason = "D3D11 texture and view creation")]

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_UNORDERED_ACCESS,
    D3D11_TEX2D_UAV1, D3D11_TEXTURE2D_DESC, D3D11_UAV_DIMENSION_TEXTURE2D,
    D3D11_UNORDERED_ACCESS_VIEW_DESC1, D3D11_UNORDERED_ACCESS_VIEW_DESC1_0, D3D11_USAGE_DEFAULT,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11UnorderedAccessView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_AYUV, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12,
    DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
};

use bsp_model::units::{CaptureFormat, FrameSize};

use super::device::GpuDevice;
use crate::error::{CallContext, GpuError, created};
use crate::pool::PoolTexture;

/// NVIDIA's PCI vendor id.
const NVIDIA: u32 = 0x10de;
/// The rows an output texture has a multiple of on an NVIDIA card (module doc).
const NVENC_ROWS: u32 = 64;

/// The rows of an output texture for a picture of `height` rows.
fn output_rows(device: &GpuDevice, height: u32) -> u32 {
    if device.adapter().vendor == NVIDIA && device.takes_spare_rows() {
        height.next_multiple_of(NVENC_ROWS)
    } else {
        height
    }
}

/// The whole size of `surface`.
pub fn surface_size(surface: &ID3D11Texture2D) -> FrameSize {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: a valid texture; the call fills the local struct.
    unsafe { surface.GetDesc(&raw mut desc) };
    FrameSize::new(desc.Width, desc.Height)
}

/// The DXGI format of a capture texture; it matches the WGC frame pool's format.
const fn dxgi(format: CaptureFormat) -> DXGI_FORMAT {
    match format {
        CaptureFormat::Bgra8 => DXGI_FORMAT_B8G8R8A8_UNORM,
        CaptureFormat::Rgba16Float(_) => DXGI_FORMAT_R16G16B16A16_FLOAT,
    }
}

/// The pixel format of a conversion output texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    /// 8-bit 4:2:0, luma plane then interleaved chroma plane (SDR).
    Nv12,
    /// 8-bit 4:4:4, one packed plane, four bytes a pixel: Cr, Cb, luma, alpha (SDR).
    Ayuv,
}

impl OutputFormat {
    /// The DXGI format of the output texture.
    pub(crate) const fn dxgi(self) -> DXGI_FORMAT {
        match self {
            Self::Nv12 => DXGI_FORMAT_NV12,
            Self::Ayuv => DXGI_FORMAT_AYUV,
        }
    }
}

/// A captured frame as the passes read it (module doc).
pub struct CaptureTexture {
    texture: ID3D11Texture2D,
    srv: [Option<ID3D11ShaderResourceView>; 1],
    size: FrameSize,
    /// The whole texture's size.
    surface: FrameSize,
    format: CaptureFormat,
}

impl CaptureTexture {
    /// The top-left `size` pixels of `surface`, a texture of `device` in `format` and at least
    /// that large. Creating the view costs the driver some microseconds, so a caller keeps it for
    /// a surface that comes again.
    pub fn of_surface(
        device: &GpuDevice,
        surface: &ID3D11Texture2D,
        size: FrameSize,
        format: CaptureFormat,
    ) -> Result<Self, GpuError> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a valid texture; the call fills the local struct.
        unsafe { surface.GetDesc(&raw mut desc) };
        if desc.Format != dxgi(format) {
            return Err(GpuError::FormatMismatch {
                expected: dxgi(format).0,
                actual: desc.Format.0,
            });
        }
        let whole = FrameSize::new(desc.Width, desc.Height);
        if whole.width < size.width || whole.height < size.height {
            return Err(GpuError::SizeMismatch { expected: size, actual: whole });
        }
        if desc.BindFlags & D3D11_BIND_SHADER_RESOURCE.0.cast_unsigned() == 0 {
            return Err(GpuError::Unsupported("a surface a shader may read"));
        }
        let mut srv = None;
        // SAFETY: a valid texture of this device; no desc views the whole resource.
        unsafe { device.device().CreateShaderResourceView(surface, None, Some(&raw mut srv)) }
            .context("CreateShaderResourceView")?;
        let srv = created("CreateShaderResourceView", srv)?;
        Ok(Self { texture: surface.clone(), srv: [Some(srv)], size, surface: whole, format })
    }

    /// A texture of our own in the size and format of `surface`, for the copies of surfaces like it
    /// ([`Self::copy_from`]).
    pub fn to_copy_into(
        device: &GpuDevice,
        surface: &ID3D11Texture2D,
        format: CaptureFormat,
    ) -> Result<Self, GpuError> {
        let whole = surface_size(surface);
        let bind = D3D11_BIND_SHADER_RESOURCE.0;
        let texture = create_texture(device, whole, dxgi(format), bind)?;
        Self::of_surface(device, &texture, whole, format)
    }

    /// Queues a copy of `surface`, whose top-left `size` pixels are the picture. The surface is
    /// read until the card ran it.
    pub fn copy_from(
        &mut self,
        device: &GpuDevice,
        surface: &ID3D11Texture2D,
        size: FrameSize,
    ) -> Result<(), GpuError> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a valid texture; the call fills the local struct.
        unsafe { surface.GetDesc(&raw mut desc) };
        let whole = FrameSize::new(desc.Width, desc.Height);
        if desc.Format != dxgi(self.format) || whole != self.surface {
            return Err(GpuError::SizeMismatch { expected: self.surface, actual: whole });
        }
        // SAFETY: two textures of this device with the same size, format and one subresource.
        unsafe { device.context().CopyResource(&self.texture, surface) };
        self.size = size;
        Ok(())
    }

    /// The surface this reads.
    pub fn texture(&self) -> &ID3D11Texture2D {
        &self.texture
    }

    /// The picture's size.
    pub fn size(&self) -> FrameSize {
        self.size
    }

    /// The whole surface's size, at least the picture's.
    pub fn surface_size(&self) -> FrameSize {
        self.surface
    }

    pub fn format(&self) -> CaptureFormat {
        self.format
    }

    pub(crate) fn srv_slot(&self) -> &[Option<ID3D11ShaderResourceView>; 1] {
        &self.srv
    }

    /// A texture of its own of `size` and `format` (tests only).
    #[cfg(test)]
    pub(crate) fn create(
        device: &GpuDevice,
        size: FrameSize,
        format: CaptureFormat,
    ) -> Result<Self, GpuError> {
        let bind = D3D11_BIND_SHADER_RESOURCE.0;
        let texture = create_texture(device, size, dxgi(format), bind)?;
        Self::of_surface(device, &texture, size, format)
    }

    /// Fills the texture with tightly packed BGRA8 rows (tests only: shipped frames come from WGC).
    #[cfg(test)]
    pub(crate) fn upload_bgra(&self, device: &GpuDevice, bgra: &[u8]) {
        assert_eq!(self.format, CaptureFormat::Bgra8);
        self.upload(device, bgra, 4);
    }

    /// Fills an FP16 texture with tightly packed rows of scRGB pixels, each `[r, g, b]` with an
    /// opaque alpha (tests only).
    #[cfg(test)]
    pub(crate) fn upload_scrgb(&self, device: &GpuDevice, rgb: &[[f32; 3]]) {
        assert!(matches!(self.format, CaptureFormat::Rgba16Float(_)));
        let bytes: Vec<u8> = rgb
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 1.0])
            .flat_map(|v| half_bits(v).to_le_bytes())
            .collect();
        self.upload(device, &bytes, 8);
    }

    #[cfg(test)]
    fn upload(&self, device: &GpuDevice, bytes: &[u8], per_pixel: u32) {
        let pitch = self.size.width * per_pixel;
        assert_eq!(bytes.len(), pitch as usize * self.size.height as usize);
        // SAFETY: the data holds `height` rows of `pitch` bytes, the whole default-usage texture.
        unsafe {
            device.context().UpdateSubresource(
                &self.texture,
                0,
                None,
                bytes.as_ptr().cast(),
                pitch,
                0,
            );
        };
    }
}

/// The IEEE half nearest to `value`, a quiet NaN for NaN (tests only).
#[cfg(test)]
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "exponents and steps")]
fn half_bits(value: f32) -> u16 {
    if value.is_nan() {
        return 0x7E00;
    }
    let bits = value.to_bits();
    let sign = u16::try_from((bits >> 16) & 0x8000).unwrap_or(0);
    let magnitude = value.abs();
    if magnitude >= 65_520.0 {
        return sign | 0x7C00;
    }
    // Halves are integers times 2^(e - 10) for e of the value's binade, at least 2^-24.
    let exponent =
        if magnitude < 2.0_f32.powi(-14) { -14 } else { magnitude.log2().floor() as i32 };
    let unit = 2.0_f32.powi(exponent - 10);
    let steps = (magnitude / unit).round_ties_even();
    let (exponent, steps) =
        if steps >= 2048.0 { (exponent + 1, steps / 2.0) } else { (exponent, steps) };
    let steps = steps as u16;
    if steps < 1024 {
        // Subnormal (or zero): the exponent field is 0.
        return sign | steps;
    }
    let biased = u16::try_from(exponent + 15).unwrap_or(0);
    sign | (biased << 10) | (steps - 1024)
}

/// A pooled conversion output (module doc).
pub struct OutputTexture {
    texture: ID3D11Texture2D,
    /// NV12: the luma and the chroma plane. AYUV: the packed plane, and an empty slot.
    uavs: [Option<ID3D11UnorderedAccessView>; 2],
    size: FrameSize,
    /// The texture's rows, at least the picture's.
    rows: u32,
    format: OutputFormat,
}

impl OutputTexture {
    /// The texture, for `nvEncRegisterResource`.
    pub fn texture(&self) -> &ID3D11Texture2D {
        &self.texture
    }

    pub fn size(&self) -> FrameSize {
        self.size
    }

    pub fn format(&self) -> OutputFormat {
        self.format
    }

    /// Whether it has rows below the picture (module doc).
    pub fn has_spare_rows(&self) -> bool {
        self.rows > self.size.height
    }

    /// The plane views, in shader register order.
    pub(crate) fn uav_slots(&self) -> &[Option<ID3D11UnorderedAccessView>; 2] {
        &self.uavs
    }

    /// Reads the planes back, tightly packed. NV12: `(luma, chroma)` with `width` bytes per row.
    /// AYUV: `(packed, empty)` with four bytes a pixel. Tests only: it waits for the GPU and
    /// reads a whole frame, which shipped code never does (PL-06).
    #[cfg(test)]
    pub(crate) fn read_planes(&self, device: &GpuDevice) -> (Vec<u8>, Vec<u8>) {
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_USAGE_STAGING,
        };
        let (width, height) = (self.size.width as usize, self.size.height as usize);
        let rows = self.rows;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: self.size.width,
            Height: rows,
            MipLevels: 1,
            ArraySize: 1,
            Format: self.format.dxgi(),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0.cast_unsigned(),
            MiscFlags: 0,
        };
        let mut staging = None;
        // SAFETY: the desc is a valid local; the out pointer is a valid local.
        unsafe { device.device().CreateTexture2D(&raw const desc, None, Some(&raw mut staging)) }
            .unwrap();
        let staging = staging.unwrap();
        // SAFETY: same size and format, both on this device.
        unsafe { device.context().CopyResource(&staging, &self.texture) };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: a CPU-readable staging texture; flags 0 waits for the copy.
        unsafe { device.context().Map(&staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped)) }
            .unwrap();
        let pitch = mapped.RowPitch as usize;
        // NV12: the luma rows, then half as many chroma rows. AYUV: the packed rows.
        let luma_rows = rows as usize;
        let (row_bytes, chroma) = match self.format {
            OutputFormat::Nv12 => (width, height / 2),
            OutputFormat::Ayuv => (width * 4, 0),
        };
        let all_rows = luma_rows + chroma;
        // SAFETY: a mapped staging texture of the format holds `all_rows` rows of `pitch` bytes;
        // the mapping lives until Unmap below.
        let bytes =
            unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * all_rows) };
        let read = |start: usize, count: usize| -> Vec<u8> {
            (start..start + count)
                .flat_map(|row| &bytes[row * pitch..row * pitch + row_bytes])
                .copied()
                .collect()
        };
        let planes = (read(0, height), read(luma_rows, chroma));
        // SAFETY: the texture was mapped above and `bytes` is not used after this.
        unsafe { device.context().Unmap(&staging, 0) };
        planes
    }
}

impl PoolTexture for OutputTexture {
    type Format = OutputFormat;

    fn create(device: &GpuDevice, size: FrameSize, format: OutputFormat) -> Result<Self, GpuError> {
        // AYUV has no half-size plane, but the conversion writes 2x2 blocks into either format
        // and the encoder takes even sizes only.
        if !size.is_even() {
            return Err(GpuError::InvalidSize { size, why: "the output needs even sides" });
        }
        let bind = D3D11_BIND_UNORDERED_ACCESS.0 | D3D11_BIND_RENDER_TARGET.0;
        let rows = output_rows(device, size.height);
        let padded = FrameSize { height: rows, ..size };
        let texture = create_texture(device, padded, format.dxgi(), bind)?;
        let uavs = match format {
            OutputFormat::Nv12 => [
                Some(plane_view(device, &texture, DXGI_FORMAT_R8_UNORM, 0)?),
                Some(plane_view(device, &texture, DXGI_FORMAT_R8G8_UNORM, 1)?),
            ],
            OutputFormat::Ayuv => {
                [Some(plane_view(device, &texture, DXGI_FORMAT_R8G8B8A8_UNORM, 0)?), None]
            }
        };
        Ok(Self { texture, uavs, size, rows, format })
    }

    fn is_current(&self, device: &GpuDevice) -> bool {
        self.rows == output_rows(device, self.size.height)
    }
}

/// A picture between two passes, luma and chroma in textures of their own: one writes them, the next
/// reads them.
pub(crate) struct Halfway {
    uavs: [Option<ID3D11UnorderedAccessView>; 2],
    views: [Option<ID3D11ShaderResourceView>; 2],
}

impl Halfway {
    /// Room for a 4:2:0 picture of `size`, both sides even.
    pub(crate) fn new(device: &GpuDevice, size: FrameSize) -> Result<Self, GpuError> {
        let bind = D3D11_BIND_UNORDERED_ACCESS.0 | D3D11_BIND_SHADER_RESOURCE.0;
        let half = FrameSize::new(size.width / 2, size.height / 2);
        let mut planes = Self { uavs: [None, None], views: [None, None] };
        let formats = [(size, DXGI_FORMAT_R8_UNORM), (half, DXGI_FORMAT_R8G8_UNORM)];
        for (((size, format), uav), view) in
            formats.into_iter().zip(&mut planes.uavs).zip(&mut planes.views)
        {
            let texture = create_texture(device, size, format, bind)?;
            *uav = Some(plane_view(device, &texture, format, 0)?);
            // SAFETY: a texture of this device bound as a shader resource; no desc views all of it.
            unsafe { device.device().CreateShaderResourceView(&texture, None, Some(view)) }
                .context("CreateShaderResourceView(halfway)")?;
        }
        Ok(planes)
    }

    pub(crate) const fn uavs(&self) -> &[Option<ID3D11UnorderedAccessView>; 2] {
        &self.uavs
    }

    pub(crate) const fn views(&self) -> &[Option<ID3D11ShaderResourceView>; 2] {
        &self.views
    }
}

fn create_texture(
    device: &GpuDevice,
    size: FrameSize,
    format: DXGI_FORMAT,
    bind: i32,
) -> Result<ID3D11Texture2D, GpuError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.width,
        Height: size.height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.cast_unsigned(),
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut texture = None;
    // SAFETY: the desc is a valid local; no initial data; the out pointer is a valid local.
    unsafe { device.device().CreateTexture2D(&raw const desc, None, Some(&raw mut texture)) }
        .context("CreateTexture2D")?;
    created("CreateTexture2D", texture)
}

fn plane_view(
    device: &GpuDevice,
    texture: &ID3D11Texture2D,
    format: DXGI_FORMAT,
    plane: u32,
) -> Result<ID3D11UnorderedAccessView, GpuError> {
    let desc = D3D11_UNORDERED_ACCESS_VIEW_DESC1 {
        Format: format,
        ViewDimension: D3D11_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_UNORDERED_ACCESS_VIEW_DESC1_0 {
            Texture2D: D3D11_TEX2D_UAV1 { MipSlice: 0, PlaneSlice: plane },
        },
    };
    let mut view = None;
    // SAFETY: a valid output texture with unordered-access binding; the desc names one of its
    // planes with that plane's view format.
    unsafe {
        device.device3().CreateUnorderedAccessView1(
            texture,
            Some(&raw const desc),
            Some(&raw mut view),
        )
    }
    .context("CreateUnorderedAccessView1")?;
    Ok(created("CreateUnorderedAccessView1", view)?.into())
}
