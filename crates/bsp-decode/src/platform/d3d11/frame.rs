//! A decoded picture in system memory ([`download`]): copied out of the card and waited for. For the
//! stills, whose small pictures the CPU keeps, and the tests; a frame that is shown or encoded stays
//! on the card.
#![expect(unsafe_code, reason = "D3D11: the read-back's texture, copy and map")]

use bsp_gpu::{PictureFormat, PictureLease};
use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

use super::device::{empty, failed};
use crate::error::DecodeError;
use crate::host::HostPicture;

/// A texture the CPU reads, for a picture like `picture` of `size`.
fn staging(picture: &PictureLease, size: FrameSize) -> Result<ID3D11Texture2D, DecodeError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.width,
        Height: size.height,
        MipLevels: 1,
        ArraySize: 1,
        Format: picture.format().dxgi(),
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0.cast_unsigned(),
        MiscFlags: 0,
    };
    let device = picture.device().device();
    let mut texture = None;
    // SAFETY: the desc is a valid local; no initial data; the out pointer is a valid local.
    unsafe { device.CreateTexture2D(&raw const desc, None, Some(&raw mut texture)) }
        .map_err(|e| failed("CreateTexture2D(read-back)", &e))?;
    texture.ok_or_else(|| empty("CreateTexture2D(read-back)"))
}

/// The planes of `picture`, shown at `pts`, in system memory (module doc).
pub fn download(picture: &PictureLease, pts: i64) -> Result<HostPicture, DecodeError> {
    let (shown, size) = (picture.shown(), picture.stored());
    let staging = staging(picture, size)?;
    let context = picture.device().context();
    // SAFETY: two textures of one device, one format and one size.
    unsafe { context.CopyResource(&staging, picture.texture()) };
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: a staging texture the CPU may read; without flags the call waits for the copy.
    unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped)) }
        .map_err(|e| failed("Map(read-back)", &e))?;
    let pitch = usize::try_from(mapped.RowPitch).unwrap_or(0);
    let height = usize::try_from(size.height).unwrap_or(0);
    let is_packed = picture.format().is_full_chroma();
    let rows = if is_packed { height } else { height + height / 2 };
    // SAFETY: a mapped texture of the format holds `rows` rows of `pitch` bytes (NV12 and P010: the
    // luma rows, then half as many of chroma) until the unmap below.
    let bytes = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * rows) };
    let planes = planes(picture.format(), shown, (bytes, pitch, height), pts);
    // SAFETY: the texture was mapped above, and `bytes` is not used after this.
    unsafe { context.Unmap(&staging, 0) };
    planes.ok_or_else(|| empty("the frame's planes"))
}

/// The picture out of a texture's rows of `pitch` bytes: `luma_rows` of luma, chroma behind them.
fn planes(
    format: PictureFormat,
    shown: FrameSize,
    (bytes, pitch, luma_rows): (&[u8], usize, usize),
    pts: i64,
) -> Option<HostPicture> {
    let width = usize::try_from(shown.width).ok()?;
    let height = usize::try_from(shown.height).ok()?;
    let mut picture = HostPicture {
        width,
        height,
        bit_depth: format.bit_depth(),
        full_chroma: format.is_full_chroma(),
        pts,
        data: Vec::new(),
    };
    let (chroma_width, chroma_height) = picture.chroma_size();
    let data = &mut picture.data;
    let row = |at: usize| bytes.get(at * pitch..(at + 1) * pitch);
    match format {
        PictureFormat::Nv12 => {
            for y in 0..height {
                data.extend_from_slice(row(y)?.get(..width)?);
            }
            for channel in 0..2 {
                for y in 0..chroma_height {
                    let pairs = row(luma_rows + y)?.as_chunks::<2>().0.get(..chroma_width)?;
                    data.extend(pairs.iter().map(|pair| pair[channel]));
                }
            }
        }
        PictureFormat::P010 => {
            // The ten bits stand at the top of each word.
            let value = |low: u8, high: u8| (u16::from_le_bytes([low, high]) >> 6).to_le_bytes();
            for y in 0..height {
                let samples = row(y)?.as_chunks::<2>().0.get(..width)?;
                data.extend(samples.iter().flat_map(|[low, high]| value(*low, *high)));
            }
            for channel in 0..2 {
                for y in 0..chroma_height {
                    let pairs = row(luma_rows + y)?.as_chunks::<4>().0.get(..chroma_width)?;
                    let of = |pair: &[u8; 4]| value(pair[2 * channel], pair[2 * channel + 1]);
                    data.extend(pairs.iter().flat_map(of));
                }
            }
        }
        PictureFormat::Ayuv => {
            // Cr, Cb, luma, alpha.
            for channel in [2, 1, 0] {
                for y in 0..height {
                    let pixels = row(y)?.as_chunks::<4>().0.get(..width)?;
                    data.extend(pixels.iter().map(|pixel| pixel[channel]));
                }
            }
        }
        PictureFormat::Y410 => {
            // Y410: Cb in the low ten bits, then luma, then Cr.
            for shift in [10, 0, 20] {
                for y in 0..height {
                    let pixels = row(y)?.as_chunks::<4>().0.get(..width)?;
                    data.extend(pixels.iter().flat_map(|pixel| {
                        let value = u32::from_le_bytes(*pixel) >> shift & 0x3ff;
                        u16::try_from(value).unwrap_or(0).to_le_bytes()
                    }));
                }
            }
        }
    }
    Some(picture)
}
