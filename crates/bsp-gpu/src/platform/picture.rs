//! A video's pictures on the card: as a decoder writes them ([`PictureArray`]) and as a shader reads
//! them ([`PictureLease`]).
//!
//! - **The array** is the decoder's alone: a decoder wants all its pictures in one array, and Windows
//!   gives no shader's view of an array with the decoder's binding (`D3D11_BIND_DECODER` \[docs\]).
//! - **A picture that is used** is copied on the card into a texture of its own, at the size that is
//!   shown ([`PictureArray::take`]): one command, nothing waits. The decoder may write its slot again
//!   at once, so the array holds what the stream refers to and nothing more.
//! - **A lease** ([`PictureLease`]) keeps such a texture until it drops, on any thread. Its owner says
//!   how many there are at most, and one is made when a picture first needs it: a player may hold
//!   eighteen and plays with nine, which is 50 MB in place of 100 at 1440p. The copy, whoever reads it and the
//!   next copy into the same texture go through the one immediate context, which keeps their order.
//! - **The end.** The device counts the decoders with pictures, until the last picture of each went
//!   ([`Counted`]): then the driver is asked for what it keeps (`GpuDevice::tidy`).
//! - **The views** give a value as a fraction of its format's largest code (`UNORM`), so one pass can
//!   filter while another gets the exact code back by rounding.
#![expect(unsafe_code, reason = "D3D11 texture and view creation and the copy between them")]

pub(crate) mod sheet;

use std::sync::{Arc, OnceLock};

use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D::D3D11_SRV_DIMENSION_TEXTURE2D;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_DECODER, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_SHADER_RESOURCE_VIEW_DESC1,
    D3D11_SHADER_RESOURCE_VIEW_DESC1_0, D3D11_TEX2D_SRV1, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_AYUV, DXGI_FORMAT_NV12, DXGI_FORMAT_P010, DXGI_FORMAT_R8_UNORM,
    DXGI_FORMAT_R8G8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM,
    DXGI_FORMAT_R16_UNORM, DXGI_FORMAT_R16G16_UNORM, DXGI_FORMAT_Y410, DXGI_SAMPLE_DESC,
};

use super::device::GpuDevice;
use crate::error::{CallContext, GpuError, created};
use crate::pool::{Lease, PoolTexture, TexturePool};

pub(crate) mod spare;

/// How a decoded picture lies in its texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureFormat {
    /// 8-bit 4:2:0: a luma plane, then one of Cb and Cr pairs.
    Nv12,
    /// 10-bit 4:2:0 as [`Self::Nv12`], the value in the upper bits of 16.
    P010,
    /// 8-bit 4:4:4 in one plane; through its view R is Cr, G is Cb, B is luma.
    Ayuv,
    /// 10-bit 4:4:4 in one plane; through its view R is Cb, G is luma, B is Cr.
    Y410,
}

impl PictureFormat {
    pub const fn dxgi(self) -> DXGI_FORMAT {
        match self {
            Self::Nv12 => DXGI_FORMAT_NV12,
            Self::P010 => DXGI_FORMAT_P010,
            Self::Ayuv => DXGI_FORMAT_AYUV,
            Self::Y410 => DXGI_FORMAT_Y410,
        }
    }

    pub const fn bit_depth(self) -> u8 {
        match self {
            Self::Nv12 | Self::Ayuv => 8,
            Self::P010 | Self::Y410 => 10,
        }
    }

    /// A chroma sample per pixel, in one plane with the luma.
    pub const fn is_full_chroma(self) -> bool {
        matches!(self, Self::Ayuv | Self::Y410)
    }

    /// The view format of each plane.
    const fn planes(self) -> [Option<DXGI_FORMAT>; 2] {
        match self {
            Self::Nv12 => [Some(DXGI_FORMAT_R8_UNORM), Some(DXGI_FORMAT_R8G8_UNORM)],
            Self::P010 => [Some(DXGI_FORMAT_R16_UNORM), Some(DXGI_FORMAT_R16G16_UNORM)],
            Self::Ayuv => [Some(DXGI_FORMAT_R8G8B8A8_UNORM), None],
            Self::Y410 => [Some(DXGI_FORMAT_R10G10B10A2_UNORM), None],
        }
    }
}

/// The pictures of one decoder (module doc).
pub struct PictureArray {
    device: Arc<GpuDevice>,
    texture: ID3D11Texture2D,
    slots: u8,
    taken: TexturePool<Taken>,
    shown: FrameSize,
    origin: [u32; 2],
    /// Behind the textures.
    counted: Arc<Counted>,
}

/// A decoder with pictures. Held by all who have one of them, and dropped behind it (module doc, The end).
struct Counted(Arc<GpuDevice>);

impl Counted {
    fn on(device: &Arc<GpuDevice>) -> Arc<Self> {
        device.decoders().came();
        Arc::new(Self(Arc::clone(device)))
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.decoders().went();
    }
}

/// How large and how many the pictures of a decoder are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureLayout {
    pub format: PictureFormat,
    /// The size the decoder writes, both sides even.
    pub stored: FrameSize,
    /// The video's own size, and where in what is stored it begins, even in 4:2:0.
    pub shown: FrameSize,
    pub origin: [u32; 2],
    /// The pictures the decoder has.
    pub slots: u8,
    /// The most leases at once, 1 to 32.
    pub leases: usize,
}

impl PictureArray {
    /// New pictures as `layout` says.
    pub fn new(device: Arc<GpuDevice>, layout: PictureLayout) -> Result<Self, GpuError> {
        Self::with(device, layout, None)
    }

    /// The same in `texture`, if there is one, whose format, stored size and slots are the layout's.
    pub fn with(
        device: Arc<GpuDevice>,
        layout: PictureLayout,
        texture: Option<ID3D11Texture2D>,
    ) -> Result<Self, GpuError> {
        let PictureLayout { format, stored, shown, origin, slots, leases } = layout;
        // 4:2:0 textures have even sides.
        let own = FrameSize::new(shown.width.next_multiple_of(2), shown.height.next_multiple_of(2));
        let sides = [(origin[0], own.width, stored.width), (origin[1], own.height, stored.height)];
        let is_inside = |(from, side, whole): (u32, u32, u32)| {
            from.checked_add(side).is_some_and(|end| end <= whole)
        };
        if !sides.into_iter().all(is_inside) {
            return Err(GpuError::SizeMismatch { expected: stored, actual: own });
        }
        if !format.is_full_chroma() && origin.iter().any(|side| side % 2 != 0) {
            return Err(GpuError::Unsupported("a picture between two chroma samples"));
        }
        let texture = match texture {
            Some(texture) => texture,
            None => create_texture(&device, format, stored, slots, D3D11_BIND_DECODER.0)?,
        };
        let taken = TexturePool::new(&device, own, format, leases)?;
        let counted = Counted::on(&device);
        Ok(Self { device, texture, slots, taken, shown, origin, counted })
    }

    /// The texture array, for the decoder's own views.
    pub fn texture(&self) -> &ID3D11Texture2D {
        &self.texture
    }

    /// Fills `slot` with rows of `pitch` bytes, a planar format's chroma behind its luma (tests only:
    /// shipped pictures come from a decoder). They go through a texture without the decoder's binding:
    /// into one with it AMD's driver writes nothing \[measured\].
    #[cfg(test)]
    pub(crate) fn upload(&self, slot: u8, bytes: &[u8], pitch: u32) {
        let mut desc = windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a valid texture; the call fills the local struct.
        unsafe { self.texture.GetDesc(&raw mut desc) };
        desc.ArraySize = 1;
        desc.BindFlags = D3D11_BIND_SHADER_RESOURCE.0.cast_unsigned();
        let mut own = None;
        // SAFETY: the desc is a valid local; no initial data; the out pointer is a valid local.
        unsafe { self.device.device().CreateTexture2D(&raw const desc, None, Some(&raw mut own)) }
            .expect("a texture");
        let own = own.expect("a texture");
        let context = self.device.context();
        // SAFETY: the data holds every row of the texture, as the tests lay it out; the call copies it.
        unsafe { context.UpdateSubresource(&own, 0, None, bytes.as_ptr().cast(), pitch, 0) };
        // SAFETY: two textures of this device in one format and size; no box copies all of it.
        unsafe {
            let slot = u32::from(slot);
            context.CopySubresourceRegion(&self.texture, slot, 0, 0, 0, &own, 0, None);
        };
    }

    /// Queues the copy of the picture in `slot` into a texture of its own (module doc); `None` when
    /// every one is leased, or for a slot the array does not have.
    ///
    /// # Errors
    ///
    /// The card gave no texture for it.
    pub fn take(&self, slot: u8) -> Result<Option<PictureLease>, GpuError> {
        let Some(place) = (slot < self.slots).then(|| self.taken.acquire()).flatten() else {
            return Ok(None);
        };
        let size = self.taken.size();
        let picture = place.texture().made(&self.device, size, self.taken.format())?;
        let FrameSize { width, height } = size;
        let [left, top] = self.origin;
        let (right, bottom) = (left + width, top + height);
        let region = D3D11_BOX { left, top, front: 0, right, bottom, back: 1 };
        let target = &picture.texture;
        // SAFETY: two textures of this device in one format; the box is the target's size, begins and
        // ends at even samples in 4:2:0 and lies inside the array's (`new`); `slot` is one of its
        // slices, checked above, and a slice's
        // number is its subresource (one mip level).
        unsafe {
            let (slot, region) = (u32::from(slot), Some(&raw const region));
            let context = self.device.context();
            context.CopySubresourceRegion(target, 0, 0, 0, 0, &self.texture, slot, region);
        };
        let (device, counted) = (Arc::clone(&self.device), Arc::clone(&self.counted));
        Ok(Some(PictureLease {
            device,
            picture,
            shown: self.shown,
            _place: place,
            _counted: counted,
        }))
    }
}

/// The place of a texture in the pool, empty until a picture needs it.
struct Taken(OnceLock<PictureTexture>);

impl PoolTexture for Taken {
    type Format = PictureFormat;

    fn create(_: &GpuDevice, _: FrameSize, _: PictureFormat) -> Result<Self, GpuError> {
        Ok(Self(OnceLock::new()))
    }

    fn is_current(&self, _: &GpuDevice) -> bool {
        true
    }
}

impl Taken {
    /// The texture, made now if there is none.
    fn made(
        &self,
        device: &GpuDevice,
        size: FrameSize,
        format: PictureFormat,
    ) -> Result<PictureTexture, GpuError> {
        if let Some(texture) = self.0.get() {
            return Ok(texture.clone());
        }
        let made = PictureTexture::new(device, size, format)?;
        Ok(self.0.get_or_init(|| made).clone())
    }
}

/// A texture a decoded picture is copied into, with a view for each of its planes.
#[derive(Clone)]
struct PictureTexture {
    texture: ID3D11Texture2D,
    /// The packed formats leave the second empty.
    views: [Option<ID3D11ShaderResourceView>; 2],
    size: FrameSize,
    format: PictureFormat,
}

impl PictureTexture {
    fn new(device: &GpuDevice, size: FrameSize, format: PictureFormat) -> Result<Self, GpuError> {
        let texture = create_texture(device, format, size, 1, D3D11_BIND_SHADER_RESOURCE.0)?;
        let mut views = [None, None];
        for ((view, plane), at) in views.iter_mut().zip(format.planes()).zip(0..) {
            if let Some(plane) = plane {
                *view = Some(plane_view(device, &texture, plane, at)?);
            }
        }
        Ok(Self { texture, views, size, format })
    }
}

/// One picture of a video, which nothing writes until this drops.
pub struct PictureLease {
    device: Arc<GpuDevice>,
    picture: PictureTexture,
    shown: FrameSize,
    /// Keeps the texture its own until this drops.
    _place: Lease<Taken>,
    /// Behind the texture.
    _counted: Arc<Counted>,
}

impl PictureLease {
    /// A picture of `samples`, the rows of `format`'s planes one behind the other, for a test without a
    /// decoder.
    ///
    /// # Errors
    ///
    /// There are not as many samples as the picture has, or the card has no such texture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn of_samples(
        device: &Arc<GpuDevice>,
        format: PictureFormat,
        shown: FrameSize,
        samples: &[u8],
    ) -> Result<Self, GpuError> {
        let (pitch, rows) = match format {
            PictureFormat::Nv12 => (shown.width, shown.height * 3 / 2),
            PictureFormat::P010 => (shown.width * 2, shown.height * 3 / 2),
            PictureFormat::Ayuv | PictureFormat::Y410 => (shown.width * 4, shown.height),
        };
        if samples.len() != (pitch * rows) as usize {
            return Err(GpuError::InvalidSize { size: shown, why: "it has other samples" });
        }
        let place = TexturePool::<Taken>::new(device, shown, format, 1)?.acquire();
        let place = place.ok_or(GpuError::PoolCapacity(0))?;
        let picture = place.texture().made(device, shown, format)?;
        let (texture, from) = (&picture.texture, samples.as_ptr().cast());
        // SAFETY: the samples hold every row of the texture (above), and the call copies them.
        unsafe { device.context().UpdateSubresource(texture, 0, None, from, pitch, 0) };
        let counted = Counted::on(device);
        Ok(Self { device: Arc::clone(device), picture, shown, _place: place, _counted: counted })
    }

    /// The device the picture lies on.
    pub fn device(&self) -> &Arc<GpuDevice> {
        &self.device
    }

    pub fn format(&self) -> PictureFormat {
        self.picture.format
    }

    /// The picture's size.
    pub fn shown(&self) -> FrameSize {
        self.shown
    }

    /// The size of its texture: the picture's, with even sides.
    pub fn stored(&self) -> FrameSize {
        self.picture.size
    }

    pub fn texture(&self) -> &ID3D11Texture2D {
        &self.picture.texture
    }

    /// The views of the picture's planes for a shader; the packed formats have one.
    pub fn views(&self) -> &[Option<ID3D11ShaderResourceView>; 2] {
        &self.picture.views
    }
}

fn create_texture(
    device: &GpuDevice,
    format: PictureFormat,
    size: FrameSize,
    slices: u8,
    bind: i32,
) -> Result<ID3D11Texture2D, GpuError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.width,
        Height: size.height,
        MipLevels: 1,
        ArraySize: u32::from(slices),
        Format: format.dxgi(),
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.cast_unsigned(),
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut texture = None;
    // SAFETY: the desc is a valid local; no initial data; the out pointer is a valid local.
    unsafe { device.device().CreateTexture2D(&raw const desc, None, Some(&raw mut texture)) }
        .context("CreateTexture2D(pictures)")?;
    created("CreateTexture2D(pictures)", texture)
}

fn plane_view(
    device: &GpuDevice,
    texture: &ID3D11Texture2D,
    format: DXGI_FORMAT,
    plane: u32,
) -> Result<ID3D11ShaderResourceView, GpuError> {
    let desc = D3D11_SHADER_RESOURCE_VIEW_DESC1 {
        Format: format,
        ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC1_0 {
            Texture2D: D3D11_TEX2D_SRV1 { MostDetailedMip: 0, MipLevels: 1, PlaneSlice: plane },
        },
    };
    let mut view = None;
    // SAFETY: a valid texture with the binding of a shader's source; the desc names one of its planes
    // with that plane's view format.
    unsafe {
        device.device3().CreateShaderResourceView1(
            texture,
            Some(&raw const desc),
            Some(&raw mut view),
        )
    }
    .context("CreateShaderResourceView1(picture)")?;
    Ok(created("CreateShaderResourceView1(picture)", view)?.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::display::software_device;

    #[test]
    fn the_device_is_tidied_once_when_the_last_picture_of_every_decoder_went() {
        let device = software_device().expect("Windows' software renderer");
        let picture = || {
            let size = FrameSize::new(64, 64);
            PictureLease::of_samples(&device, PictureFormat::Nv12, size, &[0; 64 * 96])
                .expect("a picture")
        };
        let tidied = || device.tidy().expect("the driver is asked");
        assert!(!tidied(), "nothing was decoded");
        let (first, second) = (picture(), picture());
        drop(first);
        assert!(!tidied(), "another one shows its pictures");
        drop(second);
        assert!(tidied() && !tidied());
    }
}
