//! Textures of premultiplied RGBA: a picture as the card reads it ([`Still`]), and what a pass draws a
//! film into for whoever shows it ([`Sheet`]).
//!
//! A sheet is written as whole words and read as colours, so a pass that writes the same words into a
//! buffer has the same bytes there: its texture has no type, and each of its two views gives it one.
#![expect(unsafe_code, reason = "D3D11 texture and view creation")]

use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D::D3D11_SRV_DIMENSION_TEXTURE2D;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_UNORDERED_ACCESS, D3D11_SHADER_RESOURCE_VIEW_DESC,
    D3D11_SHADER_RESOURCE_VIEW_DESC_0, D3D11_SUBRESOURCE_DATA, D3D11_TEX2D_SRV, D3D11_TEX2D_UAV,
    D3D11_TEXTURE2D_DESC, D3D11_UAV_DIMENSION_TEXTURE2D, D3D11_UNORDERED_ACCESS_VIEW_DESC,
    D3D11_UNORDERED_ACCESS_VIEW_DESC_0, D3D11_USAGE_DEFAULT, D3D11_USAGE_IMMUTABLE,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11UnorderedAccessView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R32_UINT,
    DXGI_SAMPLE_DESC,
};

use crate::error::{CallContext, GpuError, created};
use crate::platform::device::GpuDevice;

/// A picture on the card (module doc).
pub struct Still {
    view: [Option<ID3D11ShaderResourceView>; 2],
    size: FrameSize,
}

impl Still {
    /// The picture of `pixels`: red, green, blue and alpha, rows from the top, the colours not yet
    /// weighted with the alpha.
    ///
    /// # Errors
    ///
    /// There are not as many pixels as `size` has, or the card has no such texture.
    pub fn new(device: &GpuDevice, size: FrameSize, pixels: &[u8]) -> Result<Self, GpuError> {
        let bytes = u64::from(size.width) * u64::from(size.height) * 4;
        if bytes == 0 || u64::try_from(pixels.len()) != Ok(bytes) {
            return Err(GpuError::InvalidSize { size, why: "it has other pixels" });
        }
        let mut weighted = pixels.to_vec();
        for [red, green, blue, alpha] in weighted.as_chunks_mut::<4>().0 {
            for colour in [red, green, blue] {
                let share = u16::from(*colour) * u16::from(*alpha) + 127;
                *colour = u8::try_from(share / 255).unwrap_or(u8::MAX);
            }
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0.cast_unsigned(),
            ..of_size(size)
        };
        let first = D3D11_SUBRESOURCE_DATA {
            pSysMem: weighted.as_ptr().cast(),
            SysMemPitch: size.width * 4,
            SysMemSlicePitch: 0,
        };
        let mut texture = None;
        // SAFETY: the desc is a valid local; the first content holds every row of the texture (above)
        // and is copied by the call; the out pointer is a valid local.
        unsafe {
            device.device().CreateTexture2D(
                &raw const desc,
                Some(&raw const first),
                Some(&raw mut texture),
            )
        }
        .context("CreateTexture2D(still)")?;
        let texture = created("CreateTexture2D(still)", texture)?;
        Ok(Self { view: [Some(colours_of(device, &texture)?), None], size })
    }

    pub fn size(&self) -> FrameSize {
        self.size
    }

    /// In the slots of a decoded picture's planes.
    pub(crate) fn views(&self) -> &[Option<ID3D11ShaderResourceView>; 2] {
        &self.view
    }
}

/// What a pass draws a film into (module doc).
pub struct Sheet {
    texture: ID3D11Texture2D,
    words: [Option<ID3D11UnorderedAccessView>; 1],
    colours: ID3D11ShaderResourceView,
    size: FrameSize,
}

impl Sheet {
    /// # Errors
    ///
    /// The card has no texture of `size`.
    pub fn new(device: &GpuDevice, size: FrameSize) -> Result<Self, GpuError> {
        let bind = D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_UNORDERED_ACCESS.0;
        let desc = D3D11_TEXTURE2D_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_TYPELESS,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: bind.cast_unsigned(),
            ..of_size(size)
        };
        let mut texture = None;
        // SAFETY: the desc is a valid local; no initial data; the out pointer is a valid local.
        unsafe { device.device().CreateTexture2D(&raw const desc, None, Some(&raw mut texture)) }
            .context("CreateTexture2D(sheet)")?;
        let texture: ID3D11Texture2D = created("CreateTexture2D(sheet)", texture)?;
        let desc = D3D11_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_UINT,
            ViewDimension: D3D11_UAV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_UNORDERED_ACCESS_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_UAV { MipSlice: 0 },
            },
        };
        let mut words = None;
        // SAFETY: a texture of this device bound for it; a texture without a type of 32 bits a pixel
        // may be written as whole words \[docs: "Unordered Access View", typeless textures\].
        unsafe {
            device.device().CreateUnorderedAccessView(
                &texture,
                Some(&raw const desc),
                Some(&raw mut words),
            )
        }
        .context("CreateUnorderedAccessView(sheet)")?;
        let words = [Some(created("CreateUnorderedAccessView(sheet)", words)?)];
        let colours = colours_of(device, &texture)?;
        Ok(Self { texture, words, colours, size })
    }

    pub fn size(&self) -> FrameSize {
        self.size
    }

    pub fn texture(&self) -> &ID3D11Texture2D {
        &self.texture
    }

    /// What is drawn, as premultiplied colours.
    pub fn view(&self) -> &ID3D11ShaderResourceView {
        &self.colours
    }

    pub(crate) fn uav_slot(&self) -> &[Option<ID3D11UnorderedAccessView>; 1] {
        &self.words
    }

    /// Its pixels, rows without padding (tests only: it waits for the card).
    #[cfg(test)]
    pub(crate) fn read(&self, device: &GpuDevice) -> Vec<u8> {
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_USAGE_STAGING,
        };
        let desc = D3D11_TEXTURE2D_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_TYPELESS,
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0.cast_unsigned(),
            ..of_size(self.size)
        };
        let mut staging = None;
        // SAFETY: the desc is a valid local; no initial data; the out pointer is a valid local.
        unsafe { device.device().CreateTexture2D(&raw const desc, None, Some(&raw mut staging)) }
            .unwrap();
        let staging = staging.unwrap();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: two textures of this device in one size and format.
        unsafe { device.context().CopyResource(&staging, &self.texture) };
        // SAFETY: a CPU-readable staging texture; flags 0 waits for the copy.
        unsafe { device.context().Map(&staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped)) }
            .unwrap();
        let (row, rows) = (self.size.width as usize * 4, self.size.height as usize);
        let pitch = mapped.RowPitch as usize;
        // SAFETY: the mapped texture holds `rows` rows of `pitch` bytes until the Unmap below.
        let bytes = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * rows) };
        let pixels = bytes.chunks(pitch).flat_map(|line| &line[..row]).copied().collect();
        // SAFETY: mapped above, and `bytes` is not used after this.
        unsafe { device.context().Unmap(&staging, 0) };
        pixels
    }
}

/// One texture of `size`, for the caller to say what it holds and how it is used.
fn of_size(size: FrameSize) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: size.width,
        Height: size.height,
        MipLevels: 1,
        ArraySize: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..D3D11_TEXTURE2D_DESC::default()
    }
}

/// The view of `texture` that gives a byte as a share of 255.
fn colours_of(
    device: &GpuDevice,
    texture: &ID3D11Texture2D,
) -> Result<ID3D11ShaderResourceView, GpuError> {
    const COLOURS: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
    let desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: COLOURS,
        ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1 },
        },
    };
    let mut view = None;
    // SAFETY: a valid texture with the binding of a shader's source, of this format or of its family
    // without a type.
    unsafe {
        device.device().CreateShaderResourceView(
            texture,
            Some(&raw const desc),
            Some(&raw mut view),
        )
    }
    .context("CreateShaderResourceView(colours)")?;
    created("CreateShaderResourceView(colours)", view)
}
