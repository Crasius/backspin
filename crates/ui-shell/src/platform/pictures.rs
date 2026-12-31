//! The pictures egui draws with (the font atlas, the icons, the thumbnails) as textures, each with
//! the filter egui asks for.
//!
//! **Bound.** One texture for each picture egui holds, gone in the frame egui frees it; egui's
//! owners state their own bounds. The samplers are one for each combination of options in use, a
//! handful. No copy stays in system memory.
#![expect(unsafe_code, reason = "D3D11 textures, their views and samplers")]

use std::collections::HashMap;

use egui::epaint::{ImageData, ImageDelta};
use egui::{
    Color32, ColorImage, TextureFilter, TextureId, TextureOptions, TextureWrapMode, TexturesDelta,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_COMPARISON_NEVER, D3D11_FILTER,
    D3D11_FILTER_MIN_LINEAR_MAG_MIP_POINT, D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
    D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_FILTER_MIN_POINT_MAG_LINEAR_MIP_POINT,
    D3D11_SAMPLER_DESC, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP,
    D3D11_TEXTURE_ADDRESS_MIRROR, D3D11_TEXTURE_ADDRESS_WRAP, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};

use super::pipeline::Slot;
use super::{Card, byte_size_of};
use crate::error::{CallContext as _, DrawError, created};

/// A picture on the graphics card.
pub(crate) struct Picture {
    texture: ID3D11Texture2D,
    pub(crate) view: Slot<ID3D11ShaderResourceView>,
    pub(crate) sampler: Slot<ID3D11SamplerState>,
    options: TextureOptions,
    size: [u32; 2],
}

#[derive(Default)]
pub(crate) struct Pictures {
    pictures: HashMap<TextureId, Picture>,
    samplers: HashMap<TextureOptions, ID3D11SamplerState>,
}

impl Pictures {
    pub(crate) fn get(&self, id: TextureId) -> Option<&Picture> {
        self.pictures.get(&id)
    }

    /// Takes the pictures egui made or changed; before the paint that draws with them.
    pub(crate) fn take(&mut self, card: &Card, delta: &TexturesDelta) -> Result<(), DrawError> {
        for (id, changes) in &delta.set {
            for change in changes {
                self.set(card, *id, change)?;
            }
        }
        Ok(())
    }

    /// Lets go of the pictures egui freed; after the paint that may still have drawn with them.
    pub(crate) fn free(&mut self, delta: &TexturesDelta) {
        for id in &delta.free {
            self.pictures.remove(id);
        }
    }

    fn set(&mut self, card: &Card, id: TextureId, change: &ImageDelta) -> Result<(), DrawError> {
        let ImageData::Color(image) = &change.image;
        let sampler = self.sampler(card, change.options)?;
        let Some(at) = change.pos else {
            let picture = Picture::new(card, image, change.options, sampler)?;
            self.pictures.insert(id, picture);
            return Ok(());
        };
        let Some(picture) = self.pictures.get_mut(&id) else {
            tracing::warn!(?id, "a change of a picture nobody made");
            return Ok(());
        };
        if picture.options != change.options {
            (picture.options, picture.sampler) = (change.options, [Some(sampler)]);
        }
        picture.patch(card, at, image);
        Ok(())
    }

    fn sampler(
        &mut self,
        card: &Card,
        options: TextureOptions,
    ) -> Result<ID3D11SamplerState, DrawError> {
        if let Some(sampler) = self.samplers.get(&options) {
            return Ok(sampler.clone());
        }
        let sampler = sampler(card, options)?;
        self.samplers.insert(options, sampler.clone());
        Ok(sampler)
    }
}

impl Picture {
    fn new(
        card: &Card,
        image: &ColorImage,
        options: TextureOptions,
        sampler: ID3D11SamplerState,
    ) -> Result<Self, DrawError> {
        let size = size_of_image(image)?;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size[0],
            Height: size[1],
            MipLevels: 1,
            ArraySize: 1,
            // Gamma space as it is: egui blends and filters there.
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0.cast_unsigned(),
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let content = D3D11_SUBRESOURCE_DATA {
            pSysMem: image.pixels().as_ptr().cast(),
            SysMemPitch: size[0] * byte_size_of::<Color32>(),
            SysMemSlicePitch: 0,
        };
        let mut texture = None;
        // SAFETY: both structs are valid locals; the content is a whole image of the desc's size
        // (`size_of_image`), which the call copies; the out pointer is a valid local.
        unsafe {
            card.device.CreateTexture2D(
                &raw const desc,
                Some(&raw const content),
                Some(&raw mut texture),
            )
        }
        .context("CreateTexture2D(picture)")?;
        let texture = created("CreateTexture2D(picture)", texture)?;
        let mut view = None;
        // SAFETY: a texture of this device made for shaders; no desc takes the whole of it; the
        // out pointer is a valid local.
        unsafe { card.device.CreateShaderResourceView(&texture, None, Some(&raw mut view)) }
            .context("CreateShaderResourceView(picture)")?;
        let view = created("CreateShaderResourceView(picture)", view)?;
        Ok(Self { texture, view: [Some(view)], sampler: [Some(sampler)], options, size })
    }

    /// Replaces the part of the picture from `at` on by `image`.
    fn patch(&self, card: &Card, at: [usize; 2], image: &ColorImage) {
        let Some([left, top, right, bottom]) = part_of(self.size, at, image) else {
            tracing::warn!(?at, size = ?image.resolution(), of = ?self.size, "a change outside its picture");
            return;
        };
        let area = D3D11_BOX { left, top, front: 0, right, bottom, back: 1 };
        // SAFETY: the box lies inside the texture and `image` holds exactly its rows, without a gap
        // between them (`part_of`); the call copies them before it returns.
        unsafe {
            card.context.UpdateSubresource(
                &self.texture,
                0,
                Some(&raw const area),
                image.pixels().as_ptr().cast(),
                (right - left) * byte_size_of::<Color32>(),
                0,
            );
        };
    }
}

/// An image's sides, checked: it holds a pixel for each place.
fn size_of_image(image: &ColorImage) -> Result<[u32; 2], DrawError> {
    let [width, height] = image.resolution();
    let is_whole = width.checked_mul(height) == Some(image.pixels().len());
    match (u32::try_from(width), u32::try_from(height)) {
        (Ok(width), Ok(height)) if is_whole => Ok([width, height]),
        _ => Err(DrawError::TooMuch("a picture's side")),
    }
}

/// The left, top, right and bottom of `image` at `at` in a picture of `size`; none when it is empty
/// or does not lie inside.
fn part_of(size: [u32; 2], at: [usize; 2], image: &ColorImage) -> Option<[u32; 4]> {
    let [width, height] = size_of_image(image).ok()?;
    let [left, top] = [u32::try_from(at[0]).ok()?, u32::try_from(at[1]).ok()?];
    let (right, bottom) = (left.checked_add(width)?, top.checked_add(height)?);
    let is_inside = width > 0 && height > 0 && right <= size[0] && bottom <= size[1];
    is_inside.then_some([left, top, right, bottom])
}

pub(crate) fn sampler(
    card: &Card,
    options: TextureOptions,
) -> Result<ID3D11SamplerState, DrawError> {
    let wrap = match options.wrap_mode {
        TextureWrapMode::ClampToEdge => D3D11_TEXTURE_ADDRESS_CLAMP,
        TextureWrapMode::Repeat => D3D11_TEXTURE_ADDRESS_WRAP,
        TextureWrapMode::MirroredRepeat => D3D11_TEXTURE_ADDRESS_MIRROR,
    };
    let desc = D3D11_SAMPLER_DESC {
        Filter: filter(options),
        AddressU: wrap,
        AddressV: wrap,
        AddressW: wrap,
        ComparisonFunc: D3D11_COMPARISON_NEVER,
        ..D3D11_SAMPLER_DESC::default()
    };
    let mut sampler = None;
    // SAFETY: the desc and the out pointer are valid locals.
    unsafe { card.device.CreateSamplerState(&raw const desc, Some(&raw mut sampler)) }
        .context("CreateSamplerState")?;
    created("CreateSamplerState", sampler)
}

/// The filter for `options`. The textures have one level, so a mipmap mode changes nothing.
fn filter(options: TextureOptions) -> D3D11_FILTER {
    match (options.minification, options.magnification) {
        (TextureFilter::Linear, TextureFilter::Linear) => D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
        (TextureFilter::Nearest, TextureFilter::Nearest) => D3D11_FILTER_MIN_MAG_MIP_POINT,
        (TextureFilter::Linear, TextureFilter::Nearest) => D3D11_FILTER_MIN_LINEAR_MAG_MIP_POINT,
        (TextureFilter::Nearest, TextureFilter::Linear) => {
            D3D11_FILTER_MIN_POINT_MAG_LINEAR_MIP_POINT
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_goes_only_where_its_picture_is() {
        let image = ColorImage::filled([3, 2], Color32::WHITE);
        let cases = [
            ([0, 0], Some([0, 0, 3, 2])),
            ([5, 6], Some([5, 6, 8, 8])),
            ([6, 6], None),
            ([5, 7], None),
            ([usize::MAX, 0], None),
        ];
        for (at, expected) in cases {
            assert_eq!(part_of([8, 8], at, &image), expected, "{at:?}");
        }
        assert_eq!(part_of([8, 8], [0, 0], &ColorImage::filled([0, 2], Color32::WHITE)), None);
    }
}
