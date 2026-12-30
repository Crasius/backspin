//! A picture of the graphics card's read into memory ([`Readback`]): for the one that stands in the window
//! while it has no device (`super::kept`), and for the tests.
#![expect(unsafe_code, reason = "a D3D11 texture to read back and its memory")]

use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING, ID3D11Texture2D,
};

use super::Card;
use crate::error::{CallContext as _, DrawError, created};

/// A copy of a texture that can be read once the card has made it.
pub(crate) struct Readback {
    card: Card,
    texture: ID3D11Texture2D,
    pub(crate) size: [u32; 2],
}

/// Its memory, for as long as this lives.
pub(crate) struct Rows<'a> {
    of: &'a Readback,
    pub(crate) mapped: D3D11_MAPPED_SUBRESOURCE,
}

impl Readback {
    /// Has the card copy `from`, a texture of its own.
    pub(crate) fn of(card: &Card, from: &ID3D11Texture2D) -> Result<Self, DrawError> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a live texture and a valid local.
        unsafe { from.GetDesc(&raw mut desc) };
        let desc = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0.cast_unsigned(),
            MiscFlags: 0,
            ..desc
        };
        let copy = texture(card, &desc)?;
        // SAFETY: two textures of this device with the same size and format.
        unsafe { card.context.CopyResource(&copy, from) };
        Ok(Self { card: card.clone(), texture: copy, size: [desc.Width, desc.Height] })
    }

    /// Its rows. The call holds the device until the card is done with the copy.
    pub(crate) fn rows(&self) -> Result<Rows<'_>, DrawError> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        let to_read = D3D11_MAP_READ;
        // SAFETY: a texture made to be read, not mapped; the out pointer is a valid local.
        unsafe { self.card.context.Map(&self.texture, 0, to_read, 0, Some(&raw mut mapped)) }
            .context("Map(readback)")?;
        Ok(Rows { of: self, mapped })
    }
}

impl Drop for Rows<'_> {
    fn drop(&mut self) {
        // SAFETY: mapped when this was made, and the pointer goes with it.
        unsafe { self.of.card.context.Unmap(&self.of.texture, 0) };
    }
}

pub(crate) fn texture(
    card: &Card,
    desc: &D3D11_TEXTURE2D_DESC,
) -> Result<ID3D11Texture2D, DrawError> {
    let mut made = None;
    // SAFETY: the desc is valid for the call; no first content; the out pointer is a valid local.
    unsafe { card.device.CreateTexture2D(desc, None, Some(&raw mut made)) }
        .context("CreateTexture2D(readback)")?;
    created("CreateTexture2D(readback)", made)
}

/// The rows of `drawn`, one behind the other, four bytes a pixel.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn pixels(card: &Card, drawn: &ID3D11Texture2D) -> Result<Vec<u8>, DrawError> {
    let copy = Readback::of(card, drawn)?;
    let [width, height] = copy.size.map(|side| side as usize);
    let rows = copy.rows()?;
    let mut pixels = Vec::with_capacity(width * height * 4);
    for row in 0..height {
        // SAFETY: the mapped memory holds `height` rows, `RowPitch` bytes apart.
        let from =
            unsafe { rows.mapped.pData.cast::<u8>().add(row * rows.mapped.RowPitch as usize) };
        // SAFETY: each row holds `width` pixels of four bytes.
        pixels.extend_from_slice(unsafe { std::slice::from_raw_parts(from, width * 4) });
    }
    Ok(pixels)
}
